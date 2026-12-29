//! macOS app enumeration, activation, safe file/folder opening, and Google search helpers
//! for Voice Routing.
//!
//! Privacy & safety invariants:
//! - Never logs search queries, window titles, or user file paths.
//! - Refuses executable/script/installer bundles (`.app`, `.command`, `.sh`, `.pkg`, `.dmg`).
//! - Blocks path traversal outside `~/Desktop`, `~/Downloads`, and `~/Documents`.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use yap_core::routing::{LaunchableApp, VoiceRouteApp, VoiceRouting};
use yap_core::traits::YapError;

const LAUNCHABLE_APPS_CACHE_TTL: Duration = Duration::from_secs(60);
static LAUNCHABLE_APPS_CACHE: Mutex<Option<(Instant, Vec<LaunchableApp>)>> = Mutex::new(None);

/// Clears the cached list of launchable macOS `.app` bundles.
pub fn clear_launchable_apps_cache() {
    if let Ok(mut guard) = LAUNCHABLE_APPS_CACHE.lock() {
        *guard = None;
    }
}

/// RFC 3986 percent-encoding for UTF-8 URL query parameters (e.g. Google search `?q=`).
#[must_use]
pub fn percent_encode_query(q: &str) -> String {
    let mut out = String::with_capacity(q.len() * 3 / 2);
    for &b in q.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

/// Returns a clean human-readable display name for a macOS app process name.
#[must_use]
pub fn friendly_app_display_name(process_name: &str, window_title: &str) -> String {
    let trimmed = process_name.trim();
    let stem = trimmed.strip_suffix(".app").unwrap_or(trimmed).trim();
    if !stem.is_empty() {
        return stem.to_owned();
    }
    window_title.trim().to_owned()
}

/// Scans a directory (up to depth 2) for `.app` bundles and returns sorted `LaunchableApp` items.
#[must_use]
pub fn scan_app_bundles_in_dir(dir: &Path) -> Vec<LaunchableApp> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    scan_app_bundles_inner(dir, 0, &mut seen, &mut out);
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

fn scan_app_bundles_inner(
    dir: &Path,
    depth: u8,
    seen: &mut HashSet<String>,
    out: &mut Vec<LaunchableApp>,
) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(stem) = file_name.strip_suffix(".app") {
            let name = stem.trim();
            if !name.is_empty() && seen.insert(name.to_ascii_lowercase()) {
                out.push(LaunchableApp {
                    name: name.to_owned(),
                    process_name: name.to_ascii_lowercase(),
                    launch_target: path.to_string_lossy().into_owned(),
                });
            }
        } else if depth < 2 && !file_name.starts_with('.') {
            scan_app_bundles_inner(&path, depth + 1, seen, out);
        }
    }
}

/// Lists running regular macOS desktop apps (excluding Yap itself).
#[must_use]
pub fn list_running_route_apps() -> Vec<VoiceRouteApp> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_char, c_void, CStr};

        type YapMacAppEnumCallback =
            extern "C" fn(pid: i32, name_utf8: *const c_char, user_data: *mut c_void);

        extern "C" {
            fn yap_mac_list_running_apps(callback: YapMacAppEnumCallback, user_data: *mut c_void);
        }

        extern "C" fn on_app(pid: i32, name_utf8: *const c_char, user_data: *mut c_void) {
            if pid <= 0 || name_utf8.is_null() || user_data.is_null() {
                return;
            }
            // SAFETY: Valid C string and `&mut Vec<VoiceRouteApp>` for duration of synchronous call.
            unsafe {
                let apps = &mut *(user_data.cast::<Vec<VoiceRouteApp>>());
                let name = CStr::from_ptr(name_utf8).to_string_lossy().into_owned();
                if !name.trim().is_empty() {
                    apps.push(VoiceRouteApp {
                        process_name: name.to_ascii_lowercase(),
                        name,
                        window_handle: pid as isize,
                    });
                }
            }
        }

        let mut apps = Vec::new();
        unsafe {
            yap_mac_list_running_apps(on_app, (&mut apps as *mut Vec<VoiceRouteApp>).cast());
        }
        apps
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// Discovers installed macOS `.app` bundles from `/Applications`, `/System/Applications`,
/// and `~/Applications` (cached for 60 s).
#[must_use]
pub fn list_launchable_apps() -> Vec<LaunchableApp> {
    if let Ok(guard) = LAUNCHABLE_APPS_CACHE.lock() {
        if let Some((captured_at, ref apps)) = *guard {
            if captured_at.elapsed() < LAUNCHABLE_APPS_CACHE_TTL {
                return apps.clone();
            }
        }
    }

    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Applications/Utilities"),
    ];
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        roots.push(PathBuf::from(home).join("Applications"));
    }

    let mut combined = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        for app in scan_app_bundles_in_dir(&root) {
            if seen.insert(app.name.to_ascii_lowercase()) {
                combined.push(app);
            }
        }
    }
    combined.sort_by_key(|a| a.name.to_lowercase());

    if let Ok(mut guard) = LAUNCHABLE_APPS_CACHE.lock() {
        *guard = Some((Instant::now(), combined.clone()));
    }
    combined
}

/// Brings a running macOS app PID to the foreground.
#[must_use]
pub fn activate_window_for_routing(window_handle: isize) -> bool {
    if window_handle <= 0 {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn yap_mac_activate_pid(pid: i32) -> bool;
        }
        unsafe { yap_mac_activate_pid(window_handle as i32) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Launches a macOS `.app` bundle (or target path/URL) via `/usr/bin/open`.
pub fn launch_target_path_or_uri(target: &str) -> Result<(), YapError> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err(YapError::InvalidResponse("Launch target is empty".into()));
    }
    if cfg!(target_os = "macos") {
        let status = Command::new("/usr/bin/open")
            .arg(trimmed)
            .status()
            .map_err(|e| YapError::InvalidResponse(format!("Failed to launch target: {e}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(YapError::InvalidResponse(
                "macOS could not open the requested target".into(),
            ))
        }
    } else {
        Err(YapError::Unsupported(
            "macOS launch helper is only available on macOS".into(),
        ))
    }
}

/// Launches a closed macOS app, waits briefly for its window/process to appear, and activates it.
pub fn launch_app_and_wait_for_window(
    app: &LaunchableApp,
    timeout: Duration,
) -> Result<Option<isize>, YapError> {
    launch_target_path_or_uri(&app.launch_target)?;

    let expected_name = VoiceRouting::normalize(&app.name);
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for running in list_running_route_apps() {
            let norm = VoiceRouting::normalize(&running.name);
            if norm == expected_name || running.process_name.eq_ignore_ascii_case(&app.process_name)
            {
                let _ = activate_window_for_routing(running.window_handle);
                thread::sleep(Duration::from_millis(250));
                return Ok(Some(running.window_handle));
            }
        }
        thread::sleep(Duration::from_millis(120));
    }
    Ok(None)
}

/// Opens a percent-encoded Google search URL in the user's default macOS browser.
pub fn open_google_search(query: &str) -> Result<(), YapError> {
    let encoded = percent_encode_query(query.trim());
    if encoded.is_empty() {
        return Err(YapError::InvalidResponse("Search query is empty".into()));
    }
    let url = format!("https://www.google.com/search?q={encoded}");
    launch_target_path_or_uri(&url)
}

/// Safely resolves a spoken user file or folder inside `~/{Desktop,Downloads,Documents}`.
pub fn resolve_safe_user_file_or_folder(
    raw_target: &str,
    explicit_file_hint: bool,
) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    let home_path = PathBuf::from(home);
    let normalized = VoiceRouting::normalize(raw_target);

    if let Some(folder_key) = VoiceRouting::known_folder_key(&normalized) {
        let dir = if folder_key.is_empty() {
            home_path.clone()
        } else if folder_key == "Applications" {
            PathBuf::from("/Applications")
        } else {
            home_path.join(folder_key)
        };
        if dir.is_dir() {
            return Some(dir);
        }
    }

    let roots = [
        home_path.join("Desktop"),
        home_path.join("Downloads"),
        home_path.join("Documents"),
    ];
    resolve_safe_user_file_in_roots(raw_target, explicit_file_hint, &roots)
}

/// Pure testable resolver searching explicit root directories while blocking path traversal
/// and executable/script/installer extensions.
#[must_use]
pub fn resolve_safe_user_file_in_roots(
    raw_target: &str,
    _explicit_file_hint: bool,
    roots: &[PathBuf],
) -> Option<PathBuf> {
    let query = VoiceRouting::normalize_spoken_file_query(raw_target);
    if query.is_empty() {
        return None;
    }

    let path_candidate = Path::new(&query);
    if path_candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    if let Some(ext) = path_candidate.extension().and_then(|e| e.to_str()) {
        if VoiceRouting::is_blocked_file_extension(ext) {
            return None;
        }
    }

    let needle = query.to_ascii_lowercase();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if VoiceRouting::is_blocked_file_extension(ext) {
                    continue;
                }
            }
            let lower = name.to_ascii_lowercase();
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if lower == needle || stem == needle {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_app_bundles_and_blocks_traversal_and_scripts() {
        let base =
            std::env::temp_dir().join(format!("yap_mac_routing_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let apps_dir = base.join("Applications");
        let docs_dir = base.join("Documents");
        fs::create_dir_all(apps_dir.join("Safari.app")).unwrap();
        fs::create_dir_all(apps_dir.join("Utilities").join("Terminal.app")).unwrap();
        fs::create_dir_all(&docs_dir).unwrap();
        fs::write(docs_dir.join("resume.pdf"), b"pdf").unwrap();
        fs::write(docs_dir.join("evil.command"), b"#!/bin/sh").unwrap();
        fs::write(docs_dir.join("installer.dmg"), b"dmg").unwrap();

        let apps = scan_app_bundles_in_dir(&apps_dir);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["Safari", "Terminal"]);

        assert_eq!(
            resolve_safe_user_file_in_roots("resume pdf", true, std::slice::from_ref(&docs_dir)),
            Some(docs_dir.join("resume.pdf"))
        );
        assert_eq!(
            resolve_safe_user_file_in_roots("evil.command", true, std::slice::from_ref(&docs_dir)),
            None
        );
        assert_eq!(
            resolve_safe_user_file_in_roots("installer.dmg", true, std::slice::from_ref(&docs_dir)),
            None
        );
        assert_eq!(
            resolve_safe_user_file_in_roots("../etc/passwd", true, &[docs_dir]),
            None
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn percent_encodes_utf8_search_queries() {
        assert_eq!(
            percent_encode_query("hello world & rust"),
            "hello%20world%20%26%20rust"
        );
        assert_eq!(friendly_app_display_name("Notes.app", ""), "Notes");
    }
}
