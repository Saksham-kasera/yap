//! Windows desktop app enumeration, window activation, and browser Google search helpers
//! for Phase 6 Voice Routing.
//!
//! Privacy & safety invariants:
//! - Never requests Administrator / UAC elevation.
//! - Never logs search queries or window titles.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use yap_core::routing::{LaunchableApp, VoiceRouteApp, VoiceRouting};
use yap_core::traits::YapError;

const LAUNCHABLE_APPS_CACHE_TTL: Duration = Duration::from_secs(60);
static LAUNCHABLE_APPS_CACHE: Mutex<Option<(Instant, Vec<LaunchableApp>)>> = Mutex::new(None);

/// Clears the cached list of launchable Windows apps so idle memory stays minimal.
pub fn clear_launchable_apps_cache() {
    if let Ok(mut guard) = LAUNCHABLE_APPS_CACHE.lock() {
        *guard = None;
    }
}

/// Infers a real Windows executable filename from a display name or AUMID / AppID string
/// so Start Menu `.lnk` and `AppsFolder` entries match live processes instead of fake `{stem}.exe`.
#[must_use]
pub fn infer_known_process_name(name: &str, app_id: &str) -> String {
    let aliases = VoiceRouting::alias_processes_for_app_name(name);
    if let Some(&first) = aliases.first() {
        return first.to_owned();
    }

    let trimmed_id = app_id.trim();
    if let Some(exe_name) = trimmed_id
        .rsplit(['\\', '/'])
        .next()
        .filter(|seg| seg.to_ascii_lowercase().ends_with(".exe"))
    {
        return exe_name.to_owned();
    }

    let id_upper = trimmed_id.to_ascii_uppercase();
    if let Some(pos) = id_upper.find(".EXE") {
        let before = &trimmed_id[..pos + 4];
        if let Some(seg) = before.rsplit(['.', '\\', '/']).nth(1) {
            if !seg.is_empty()
                && seg
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return format!("{seg}.exe");
            }
        }
    }

    format!("{}.exe", name.trim())
}

/// RFC 3986 percent-encoding for UTF-8 URL query parameters (e.g. Google search `?q=`).
///
/// Unreserved ASCII bytes (`A-Z`, `a-z`, `0-9`, `-`, `_`, `.`, `~`) pass through unchanged;
/// all other UTF-8 bytes (including spaces and non-ASCII Devanagari/emoji) are encoded as `%XX`.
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

/// Derives a friendly human-readable app display name from an executable filename and window title.
#[must_use]
pub fn friendly_app_display_name(process_name: &str, window_title: &str) -> String {
    let lower = process_name.trim().to_ascii_lowercase();
    let known = match lower.as_str() {
        "windowsterminal.exe" | "wt.exe" => Some("Terminal"),
        "pwsh.exe" | "powershell.exe" => Some("PowerShell"),
        "cmd.exe" => Some("Command Prompt"),
        "code.exe" => Some("Visual Studio Code"),
        "cursor.exe" => Some("Cursor"),
        "chrome.exe" => Some("Google Chrome"),
        "msedge.exe" => Some("Microsoft Edge"),
        "brave.exe" => Some("Brave"),
        "firefox.exe" => Some("Firefox"),
        "winword.exe" => Some("Microsoft Word"),
        "whatsapp.exe" => Some("WhatsApp"),
        "discord.exe" => Some("Discord"),
        "slack.exe" => Some("Slack"),
        "notepad.exe" => Some("Notepad"),
        "outlook.exe" | "olk.exe" => Some("Outlook"),
        _ => None,
    };
    if let Some(name) = known {
        return name.to_owned();
    }

    let trimmed_exe = process_name.trim();
    let stem = trimmed_exe
        .strip_suffix(".exe")
        .or_else(|| trimmed_exe.strip_suffix(".EXE"))
        .unwrap_or(trimmed_exe)
        .trim();
    if !stem.is_empty() {
        return stem.to_owned();
    }

    window_title.trim().to_owned()
}

/// Enumerates visible, non-toolwindow top-level desktop windows (excluding Yap itself)
/// for Phase 6 voice routing (`"type in Terminal, ..."`, `"send to Discord ..."`).
#[must_use]
pub fn list_running_route_apps() -> Vec<VoiceRouteApp> {
    #[cfg(windows)]
    {
        win_impl::enumerate_route_apps()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Restores (if minimized) and activates a target Win32 top-level window for voice routing,
/// waiting ~80 ms for focus settle and verifying `GetForegroundWindow() == hwnd`.
#[must_use]
pub fn activate_window_for_routing(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }

    #[cfg(windows)]
    {
        win_impl::activate_window(hwnd)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Opens `https://www.google.com/search?q=<encoded>` in the user's default browser via `ShellExecuteW`.
pub fn open_google_search(query: &str) -> Result<(), YapError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(YapError::InsertionError(
            "Google search query must not be empty".into(),
        ));
    }

    let url = format!(
        "https://www.google.com/search?q={}",
        percent_encode_query(trimmed)
    );

    #[cfg(windows)]
    {
        win_impl::shell_open_url(&url)
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Err(YapError::Unsupported(
            "ShellExecuteW browser launch is only available on Windows".into(),
        ))
    }
}

const MAX_START_MENU_DEPTH: usize = 4;
const MAX_START_MENU_SHORTCUTS: usize = 600;
const MAX_USER_FILE_DEPTH: usize = 2;
const MAX_USER_FILE_ENTRIES: usize = 1_500;

fn builtin_launchable_apps() -> Vec<LaunchableApp> {
    const BUILTINS: &[(&str, &str, &str)] = &[
        ("Notepad", "notepad.exe", "notepad.exe"),
        ("Calculator", "calc.exe", "calc.exe"),
        ("Terminal", "WindowsTerminal.exe", "wt.exe"),
        ("PowerShell", "pwsh.exe", "powershell.exe"),
        ("Command Prompt", "cmd.exe", "cmd.exe"),
        ("File Explorer", "explorer.exe", "explorer.exe"),
        ("Settings", "SystemSettings.exe", "ms-settings:"),
        ("Paint", "mspaint.exe", "mspaint.exe"),
        ("Snipping Tool", "SnippingTool.exe", "snippingtool.exe"),
        ("Task Manager", "Taskmgr.exe", "taskmgr.exe"),
        ("Google Chrome", "chrome.exe", "chrome.exe"),
        ("Microsoft Edge", "msedge.exe", "msedge.exe"),
        ("Visual Studio Code", "Code.exe", "code.exe"),
        ("Microsoft Word", "WINWORD.EXE", "winword.exe"),
        ("Microsoft Excel", "EXCEL.EXE", "excel.exe"),
        ("Microsoft PowerPoint", "POWERPNT.EXE", "powerpnt.exe"),
        ("WhatsApp", "WhatsApp.exe", "whatsapp:"),
        ("Discord", "Discord.exe", "discord:"),
        ("Spotify", "Spotify.exe", "spotify:"),
    ];
    BUILTINS
        .iter()
        .map(|&(name, process_name, launch_target)| LaunchableApp {
            name: name.to_owned(),
            process_name: process_name.to_owned(),
            launch_target: launch_target.to_owned(),
        })
        .collect()
}

fn collect_start_menu_shortcuts(
    dir: &Path,
    depth: usize,
    seen_names: &mut HashSet<String>,
    out: &mut Vec<LaunchableApp>,
) {
    if depth > MAX_START_MENU_DEPTH || out.len() >= MAX_START_MENU_SHORTCUTS {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_START_MENU_SHORTCUTS {
            break;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_start_menu_shortcuts(&path, depth + 1, seen_names, out);
        } else if meta.is_file() {
            let is_lnk = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            if !is_lnk {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let trimmed = stem.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower_stem = trimmed.to_ascii_lowercase();
            if lower_stem.contains("uninstall") || lower_stem.contains("readme") {
                continue;
            }
            let norm = VoiceRouting::normalize(trimmed);
            if norm.is_empty() || !seen_names.insert(norm) {
                continue;
            }
            out.push(LaunchableApp {
                name: trimmed.to_owned(),
                process_name: infer_known_process_name(trimmed, ""),
                launch_target: path.to_string_lossy().into_owned(),
            });
        }
    }
}

/// Discovers installed launchable apps by merging Windows `FOLDERID_AppsFolder`
/// (both Win32 and MSIX/Store apps), Start Menu `.lnk` shortcuts, and built-in Windows apps & URIs.
///
/// Results are cached in RAM for 60 seconds and cleared on `clear_launchable_apps_cache()`.
#[must_use]
pub fn list_launchable_apps() -> Vec<LaunchableApp> {
    if let Ok(guard) = LAUNCHABLE_APPS_CACHE.lock() {
        if let Some((cached_at, ref apps)) = *guard {
            if cached_at.elapsed() < LAUNCHABLE_APPS_CACHE_TTL {
                return apps.clone();
            }
        }
    }

    let mut apps = Vec::new();
    let mut seen_names = HashSet::new();

    #[cfg(windows)]
    {
        for entry in win_impl::enumerate_apps_folder() {
            let norm = VoiceRouting::normalize(&entry.name);
            if !norm.is_empty() && seen_names.insert(norm) {
                apps.push(entry);
            }
        }
    }

    for env_var in ["APPDATA", "ProgramData"] {
        if let Some(base) = std::env::var_os(env_var) {
            let menu_dir = PathBuf::from(base)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            collect_start_menu_shortcuts(&menu_dir, 0, &mut seen_names, &mut apps);
        }
    }

    for builtin in builtin_launchable_apps() {
        let norm = VoiceRouting::normalize(&builtin.name);
        if seen_names.insert(norm) {
            apps.push(builtin);
        }
    }

    if let Ok(mut guard) = LAUNCHABLE_APPS_CACHE.lock() {
        *guard = Some((Instant::now(), apps.clone()));
    }

    apps
}

fn is_safe_path_no_parent_traversal(path: &Path) -> bool {
    !path.components().any(|c| matches!(c, Component::ParentDir))
}

fn is_file_extension_safe(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => !VoiceRouting::is_blocked_file_extension(ext),
        None => true,
    }
}

fn search_user_roots(
    dir: &Path,
    depth: usize,
    query_lower: &str,
    stem_query_lower: &str,
    explicit_file_hint: bool,
    visited: &mut usize,
) -> Option<PathBuf> {
    if depth > MAX_USER_FILE_DEPTH || *visited >= MAX_USER_FILE_ENTRIES {
        return None;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if *visited >= MAX_USER_FILE_ENTRIES {
            break;
        }
        *visited += 1;

        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let name_lower = name.to_ascii_lowercase();
        let Ok(meta) = entry.metadata() else {
            continue;
        };

        if meta.is_file() {
            if !is_file_extension_safe(&path) {
                continue;
            }
            if name_lower == query_lower {
                return Some(path);
            }
            if explicit_file_hint {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if stem.to_ascii_lowercase() == stem_query_lower {
                        return Some(path);
                    }
                }
            }
        } else if meta.is_dir() {
            if explicit_file_hint && name_lower == query_lower {
                return Some(path);
            }
            if depth < MAX_USER_FILE_DEPTH {
                subdirs.push(path);
            }
        }
    }

    for sub in subdirs {
        if let Some(hit) = search_user_roots(
            &sub,
            depth + 1,
            query_lower,
            stem_query_lower,
            explicit_file_hint,
            visited,
        ) {
            return Some(hit);
        }
    }

    None
}

/// Resolves a spoken user folder or safe file path strictly within `user_home` / `search_roots`,
/// rejecting path traversal (`..`), paths outside `user_home`, and blocked executable/script types.
#[must_use]
pub fn resolve_safe_user_file_in_roots(
    raw_target: &str,
    explicit_file_hint: bool,
    user_home: &Path,
    search_roots: &[PathBuf],
) -> Option<PathBuf> {
    let trimmed = raw_target.trim();
    if trimmed.is_empty() {
        return None;
    }

    let normalized = VoiceRouting::normalize(trimmed);
    if let Some(folder_name) = VoiceRouting::known_folder_key(&normalized) {
        let candidate = if folder_name.is_empty() {
            user_home.to_path_buf()
        } else {
            user_home.join(folder_name)
        };
        if candidate.is_dir() {
            return Some(candidate);
        }
    }

    let looks_absolute =
        trimmed.contains(':') || trimmed.starts_with('\\') || trimmed.starts_with('/');
    if looks_absolute {
        let candidate = PathBuf::from(trimmed);
        if !is_safe_path_no_parent_traversal(&candidate) || !candidate.exists() {
            return None;
        }
        let Ok(canon_home) = std::fs::canonicalize(user_home) else {
            return None;
        };
        let Ok(canon_target) = std::fs::canonicalize(&candidate) else {
            return None;
        };
        if !canon_target.starts_with(&canon_home) {
            return None;
        }
        if canon_target.is_file() && !is_file_extension_safe(&canon_target) {
            return None;
        }
        return Some(canon_target);
    }

    let query = VoiceRouting::normalize_spoken_file_query(trimmed);
    let query_lower = query.to_ascii_lowercase();
    let stem_query_lower = trimmed.to_ascii_lowercase();

    // Prevent matching dangerous extension names even if typed/spoken explicitly.
    if let Some(ext) = Path::new(&query).extension().and_then(|e| e.to_str()) {
        if VoiceRouting::is_blocked_file_extension(ext) {
            return None;
        }
    }

    let mut visited = 0usize;
    for root in search_roots {
        if !root.is_dir() {
            continue;
        }
        if let Some(found) = search_user_roots(
            root,
            0,
            &query_lower,
            &stem_query_lower,
            explicit_file_hint,
            &mut visited,
        ) {
            return Some(found);
        }
    }

    None
}

/// Resolves a spoken user folder or safe file inside `%USERPROFILE%` (`Desktop`, `Downloads`, `Documents`).
#[must_use]
pub fn resolve_safe_user_file_or_folder(
    raw_target: &str,
    explicit_file_hint: bool,
) -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
    let search_roots = [
        home.join("Desktop"),
        home.join("Downloads"),
        home.join("Documents"),
    ];
    resolve_safe_user_file_in_roots(raw_target, explicit_file_hint, &home, &search_roots)
}

/// Opens a file, folder, executable, `.lnk` shortcut, `aumid:<AppID>`, or registered app URI
/// directly via Win32 (`IApplicationActivationManager` for `aumid:`, else `ShellExecuteW` `"open"`
/// verb; zero `cmd.exe`, zero UAC elevation, never logs `target`).
pub fn launch_target_path_or_uri(target: &str) -> Result<(), YapError> {
    launch_target_returning_pid(target).map(|_| ())
}

fn launch_target_returning_pid(target: &str) -> Result<Option<u32>, YapError> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err(YapError::InsertionError(
            "Launch target must not be empty".into(),
        ));
    }

    #[cfg(windows)]
    {
        if let Some(aumid) = trimmed.strip_prefix("aumid:") {
            let clean_aumid = aumid.trim();
            if clean_aumid.is_empty() {
                return Err(YapError::InsertionError(
                    "Application ID must not be empty".into(),
                ));
            }
            return win_impl::activate_aumid(clean_aumid);
        }
        win_impl::shell_open_url(trimmed).map(|()| None)
    }
    #[cfg(not(windows))]
    {
        let _ = trimmed;
        Err(YapError::Unsupported(
            "Windows app launch is only available on Windows".into(),
        ))
    }
}

fn matches_expected_process(
    candidate_proc: &str,
    expected_proc_lower: &str,
    alias_procs: &[&str],
) -> bool {
    let lower = candidate_proc.trim().to_ascii_lowercase();
    if !expected_proc_lower.is_empty() && lower == expected_proc_lower {
        return true;
    }
    alias_procs
        .iter()
        .any(|alias| lower.eq_ignore_ascii_case(alias))
}

/// Launches a closed app via `IApplicationActivationManager` / `ShellExecuteW`, polls for its
/// visible window up to `timeout` (matching PID, expected exe, alias exes, display name, or a
/// newly foregrounded window), waits briefly for input readiness, activates the final non-splash
/// window, and returns the matching `VoiceRouteApp`.
#[must_use]
pub fn launch_app_and_wait_for_window(
    app: &LaunchableApp,
    timeout: Duration,
) -> Option<VoiceRouteApp> {
    #[cfg(windows)]
    {
        let before_hwnds: HashSet<isize> = win_impl::enumerate_route_apps_with_pids()
            .into_iter()
            .map(|(r, _)| r.window_handle)
            .collect();

        let launched_pid = launch_target_returning_pid(&app.launch_target).ok()?;
        let target_norm = VoiceRouting::normalize(&app.name);
        let target_proc_lower = app.process_name.to_ascii_lowercase();
        let alias_procs = VoiceRouting::alias_processes_for_app_name(&app.name);
        let target_is_explorer = target_proc_lower == "explorer.exe"
            || target_norm == "file explorer"
            || target_norm == "explorer";
        let deadline = Instant::now() + timeout;

        let mut matched: Option<(VoiceRouteApp, u32)> = None;
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
            let running = win_impl::enumerate_route_apps_with_pids();
            let live_fg = win_impl::foreground_hwnd_raw();

            if let Some(hit) = running.iter().find(|(r, pid)| {
                (launched_pid.is_some() && launched_pid == Some(*pid))
                    || matches_expected_process(&r.process_name, &target_proc_lower, alias_procs)
                    || VoiceRouting::normalize(&r.name) == target_norm
            }) {
                matched = Some(hit.clone());
                break;
            }

            if live_fg != 0 && !before_hwnds.contains(&live_fg) {
                if let Some(hit) = running.into_iter().find(|(r, _)| {
                    r.window_handle == live_fg
                        && !r.process_name.eq_ignore_ascii_case("yap.exe")
                        && (target_is_explorer
                            || !r.process_name.eq_ignore_ascii_case("explorer.exe"))
                }) {
                    matched = Some(hit);
                    break;
                }
            }
        }

        let (initial_app, initial_pid) = matched?;
        if let Some(pid) = launched_pid.or(Some(initial_pid)) {
            win_impl::wait_for_input_idle_briefly(pid, 1_000);
        }
        // Allow modern WinUI3 / Electron / Chromium editors to finish replacing splash windows & focusing inputs.
        thread::sleep(Duration::from_millis(350));

        let final_running = win_impl::enumerate_route_apps_with_pids();
        let final_app = final_running
            .into_iter()
            .find(|(r, pid)| {
                (launched_pid.is_some() && launched_pid == Some(*pid))
                    || *pid == initial_pid
                    || matches_expected_process(&r.process_name, &target_proc_lower, alias_procs)
                    || VoiceRouting::normalize(&r.name) == target_norm
            })
            .map(|(r, _)| r)
            .unwrap_or(initial_app);

        let _ = activate_window_for_routing(final_app.window_handle);
        Some(final_app)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, timeout);
        None
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::thread;
    use std::time::Duration;

    use windows::core::{w, BOOL, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, HWND, LPARAM, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentThreadId, OpenProcess, WaitForInputIdle,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Shell::{
        ApplicationActivationManager, BHID_EnumItems, FOLDERID_AppsFolder,
        IApplicationActivationManager, IEnumShellItems, IShellItem, SHGetKnownFolderItem,
        ShellExecuteW, AO_NONE, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowTextLengthW,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        SetForegroundWindow, ShowWindow, GWL_EXSTYLE, SW_RESTORE, SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
    };

    use crate::power::process_name_for_pid;

    const ACTIVATE_POLL_INTERVAL: Duration = Duration::from_millis(20);
    const ACTIVATE_TIMEOUT: Duration = Duration::from_millis(240);

    struct ComStaGuard {
        should_uninitialize: bool,
    }

    impl ComStaGuard {
        fn init() -> Option<Self> {
            // SAFETY: Initializes COM STA for Shell/AppsFolder APIs.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if hr == S_OK || hr == S_FALSE {
                Some(Self {
                    should_uninitialize: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Some(Self {
                    should_uninitialize: false,
                })
            } else {
                None
            }
        }
    }

    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.should_uninitialize {
                // SAFETY: Paired with successful `CoInitializeEx`.
                unsafe { CoUninitialize() };
            }
        }
    }

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0 .0.is_null() {
                // SAFETY: Owned Win32 handle.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn take_pwstr_and_free(pwstr: windows::core::PWSTR) -> Option<String> {
        if pwstr.is_null() {
            return None;
        }
        // SAFETY: Reads null-terminated UTF-16 string returned by Shell APIs and frees with `CoTaskMemFree`.
        let text = unsafe { pwstr.to_string().ok() };
        unsafe { CoTaskMemFree(Some(pwstr.0.cast::<c_void>())) };
        text.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    }

    pub(super) fn enumerate_apps_folder() -> Vec<LaunchableApp> {
        let Some(_com) = ComStaGuard::init() else {
            return Vec::new();
        };

        let Ok(folder_item) = (unsafe {
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
        }) else {
            return Vec::new();
        };

        let Ok(enumerator) =
            (unsafe { folder_item.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) })
        else {
            return Vec::new();
        };

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        loop {
            let mut item_slot: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            let hr = unsafe { enumerator.Next(&mut item_slot, Some(&mut fetched)) };
            if hr.is_err() || fetched == 0 {
                break;
            }
            let Some(item) = item_slot[0].take() else {
                break;
            };
            let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }
                .ok()
                .and_then(take_pwstr_and_free);
            let app_id = unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) }
                .ok()
                .and_then(take_pwstr_and_free);

            let (Some(name), Some(app_id)) = (name, app_id) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if lower.contains("uninstall")
                || lower.contains("readme")
                || lower.starts_with("documentation for ")
            {
                continue;
            }
            let norm = VoiceRouting::normalize(&name);
            if norm.is_empty() || !seen.insert(norm) {
                continue;
            }

            let process_name = infer_known_process_name(&name, &app_id);
            out.push(LaunchableApp {
                name,
                process_name,
                launch_target: format!("aumid:{app_id}"),
            });
            if out.len() >= MAX_START_MENU_SHORTCUTS {
                break;
            }
        }

        out
    }

    pub(super) fn activate_aumid(aumid: &str) -> Result<Option<u32>, YapError> {
        if let Some(_com) = ComStaGuard::init() {
            if let Ok(manager) = unsafe {
                CoCreateInstance::<_, IApplicationActivationManager>(
                    &ApplicationActivationManager,
                    None,
                    CLSCTX_ALL,
                )
            } {
                let wide_id = HSTRING::from(aumid);
                if let Ok(pid) =
                    unsafe { manager.ActivateApplication(&wide_id, PCWSTR::null(), AO_NONE) }
                {
                    return Ok(if pid != 0 { Some(pid) } else { None });
                }
            }
        }

        // Fallback: open via `explorer.exe shell:AppsFolder\<aumid>`
        let args = format!("shell:AppsFolder\\{aumid}");
        let wide_args: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("explorer.exe"),
                PCWSTR(wide_args.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result.0 as isize) > 32 {
            Ok(None)
        } else {
            Err(YapError::InsertionError(format!(
                "ShellExecuteW failed to launch app (code {})",
                result.0 as isize
            )))
        }
    }

    pub(super) fn foreground_hwnd_raw() -> isize {
        // SAFETY: Safe Win32 foreground handle query.
        unsafe { GetForegroundWindow().0 as isize }
    }

    pub(super) fn wait_for_input_idle_briefly(pid: u32, timeout_ms: u32) {
        if pid == 0 {
            return;
        }
        // SAFETY: Limited query handle only; ignores errors on protected/Store/non-GUI processes.
        if let Ok(proc_h) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            let _guard = HandleGuard(proc_h);
            let _ = unsafe { WaitForInputIdle(_guard.0, timeout_ms) };
        }
    }

    struct EnumState {
        self_pid: u32,
        seen_processes: HashSet<String>,
        apps: Vec<(VoiceRouteApp, u32)>,
    }

    fn read_window_title(hwnd: HWND) -> String {
        // SAFETY: Queries title length and copies into bounded stack/heap UTF-16 buffer.
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize).saturating_add(1).min(512)];
        let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize])
            .trim()
            .to_owned()
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if lparam.0 == 0 {
            return BOOL(0);
        }
        // SAFETY: `lparam` points to `EnumState` on the stack of `enumerate_route_apps`.
        let state = unsafe { &mut *(lparam.0 as *mut EnumState) };

        // SAFETY: Queries visibility and extended style of a valid enumerated HWND.
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }

        let title = read_window_title(hwnd);
        if title.is_empty() {
            return BOOL(1);
        }

        let mut pid = 0u32;
        let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || pid == state.self_pid {
            return BOOL(1);
        }

        let Some(process_name) = process_name_for_pid(pid) else {
            return BOOL(1);
        };
        let lower_proc = process_name.to_ascii_lowercase();
        if lower_proc == "yap.exe" {
            return BOOL(1);
        }

        // EnumWindows iterates in top-to-bottom Z-order, so keep the most recent window per exe.
        if !state.seen_processes.insert(lower_proc) {
            return BOOL(1);
        }

        let name = friendly_app_display_name(&process_name, &title);
        state.apps.push((
            VoiceRouteApp {
                name,
                process_name,
                window_handle: hwnd.0 as isize,
            },
            pid,
        ));

        BOOL(1)
    }

    pub(super) fn enumerate_route_apps_with_pids() -> Vec<(VoiceRouteApp, u32)> {
        let mut state = EnumState {
            self_pid: std::process::id(),
            seen_processes: HashSet::new(),
            apps: Vec::new(),
        };

        // SAFETY: `&mut state` remains valid for the synchronous duration of `EnumWindows`.
        let _ = unsafe {
            EnumWindows(
                Some(enum_windows_proc),
                LPARAM((&mut state as *mut EnumState) as isize),
            )
        };

        state.apps
    }

    pub(super) fn enumerate_route_apps() -> Vec<VoiceRouteApp> {
        enumerate_route_apps_with_pids()
            .into_iter()
            .map(|(app, _)| app)
            .collect()
    }

    pub(super) fn activate_window(hwnd_raw: isize) -> bool {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        // SAFETY: Validates handle before issuing show/focus requests.
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return false;
        }

        if unsafe { IsIconic(hwnd) }.as_bool() {
            // SAFETY: Restores minimized target window before bringing to foreground.
            let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
        }

        // SAFETY: First attempt direct foreground activation.
        let _ = unsafe { SetForegroundWindow(hwnd) };
        if unsafe { GetForegroundWindow() == hwnd } {
            return true;
        }

        // Bypass Windows foreground lock cleanly by briefly attaching input state to the current
        // foreground thread (standard Win32 pattern, zero elevation, always detached immediately).
        let fg = unsafe { GetForegroundWindow() };
        let fg_tid = if !fg.0.is_null() {
            unsafe { GetWindowThreadProcessId(fg, None) }
        } else {
            0
        };
        let cur_tid = unsafe { GetCurrentThreadId() };
        if fg_tid != 0 && fg_tid != cur_tid {
            let attached = unsafe { AttachThreadInput(cur_tid, fg_tid, true) }.as_bool();
            let _ = unsafe { BringWindowToTop(hwnd) };
            let _ = unsafe { SetForegroundWindow(hwnd) };
            if attached {
                let _ = unsafe { AttachThreadInput(cur_tid, fg_tid, false) };
            }
        }

        let deadline = Instant::now() + ACTIVATE_TIMEOUT;
        while Instant::now() < deadline {
            if unsafe { GetForegroundWindow() == hwnd } {
                return true;
            }
            thread::sleep(ACTIVATE_POLL_INTERVAL);
        }

        unsafe { GetForegroundWindow() == hwnd }
    }

    pub(super) fn shell_open_url(url: &str) -> Result<(), YapError> {
        let wide_url: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();

        // SAFETY: Launches an `https://` URL using the user's registered browser handler.
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide_url.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };

        // Per Win32 `ShellExecuteW` spec, values > 32 indicate success.
        if (result.0 as isize) > 32 {
            Ok(())
        } else {
            Err(YapError::InsertionError(format!(
                "ShellExecuteW failed to open browser (code {})",
                result.0 as isize
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encode_query_encodes_spaces_reserved_and_utf8_bytes() {
        assert_eq!(percent_encode_query("hello world"), "hello%20world");
        assert_eq!(
            percent_encode_query("rust + tokio & a=b?c#d/e"),
            "rust%20%2B%20tokio%20%26%20a%3Db%3Fc%23d%2Fe"
        );
        assert_eq!(percent_encode_query("AZaz09-_.~"), "AZaz09-_.~");
        // Devanagari UTF-8 bytes for "नम" (E0 A4 A8 E0 A4 AE)
        assert_eq!(percent_encode_query("नम"), "%E0%A4%A8%E0%A4%AE");
    }

    #[test]
    fn open_google_search_rejects_empty_query() {
        assert!(open_google_search("").is_err());
        assert!(open_google_search("   \t\n ").is_err());
    }

    #[test]
    fn activate_window_for_routing_returns_false_for_zero_and_invalid_hwnd() {
        assert!(!activate_window_for_routing(0));
        assert!(!activate_window_for_routing(-1));
    }

    #[test]
    fn friendly_app_display_name_normalizes_known_and_custom_exes() {
        assert_eq!(
            friendly_app_display_name("WindowsTerminal.exe", "PowerShell"),
            "Terminal"
        );
        assert_eq!(
            friendly_app_display_name("Code.exe", "main.rs - VS Code"),
            "Visual Studio Code"
        );
        assert_eq!(
            friendly_app_display_name("Obsidian.exe", "Notes"),
            "Obsidian"
        );
        assert_eq!(friendly_app_display_name("", "My App"), "My App");
    }

    #[test]
    fn list_running_route_apps_excludes_self_and_does_not_panic() {
        let apps = list_running_route_apps();
        assert!(apps
            .iter()
            .all(|a| !a.process_name.eq_ignore_ascii_case("yap.exe")));
    }

    #[test]
    fn resolve_safe_user_file_in_roots_handles_folders_files_traversal_and_blocklist() {
        let base = std::env::temp_dir().join(format!(
            "yap_route_files_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let downloads = base.join("Downloads");
        let docs = base.join("Documents");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&docs).unwrap();

        let notes = docs.join("notes.txt");
        let resume = downloads.join("Resume.pdf");
        let report = docs.join("report.docx");
        let bad_bat = downloads.join("helper.bat");
        let bad_ps1 = downloads.join("run.ps1");
        let bad_exe = downloads.join("setup.exe");
        for f in [&notes, &resume, &report, &bad_bat, &bad_ps1, &bad_exe] {
            std::fs::write(f, b"x").unwrap();
        }

        let roots = vec![downloads.clone(), docs.clone()];

        assert_eq!(
            resolve_safe_user_file_in_roots("Downloads", false, &base, &roots),
            Some(downloads.clone())
        );
        assert_eq!(
            resolve_safe_user_file_in_roots("notes.txt", true, &base, &roots),
            Some(notes)
        );
        assert_eq!(
            resolve_safe_user_file_in_roots("resume pdf", false, &base, &roots),
            Some(resume)
        );
        assert_eq!(
            resolve_safe_user_file_in_roots("report", true, &base, &roots),
            Some(report)
        );

        assert!(resolve_safe_user_file_in_roots("helper.bat", true, &base, &roots).is_none());
        assert!(resolve_safe_user_file_in_roots("run.ps1", true, &base, &roots).is_none());
        assert!(resolve_safe_user_file_in_roots("setup.exe", true, &base, &roots).is_none());

        let traversal = format!("{}\\..\\Windows\\System32\\cmd.exe", base.display());
        assert!(resolve_safe_user_file_in_roots(&traversal, true, &base, &roots).is_none());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn infer_known_process_name_maps_display_names_and_aumids() {
        assert_eq!(infer_known_process_name("Google Chrome", ""), "chrome.exe");
        assert_eq!(
            infer_known_process_name("Visual Studio Code", "Microsoft.VisualStudioCode"),
            "code.exe"
        );
        assert_eq!(
            infer_known_process_name("Word", "Microsoft.Office.WINWORD.EXE.15"),
            "winword.exe"
        );
        assert_eq!(
            infer_known_process_name("CustomTool", "C:\\Apps\\CustomTool.exe"),
            "CustomTool.exe"
        );
        assert_eq!(
            infer_known_process_name("SomeApp", "Vendor.SomeApp.EXE.1"),
            "SomeApp.exe"
        );
    }

    #[test]
    fn launchable_apps_cache_populates_and_clears_cleanly() {
        clear_launchable_apps_cache();
        let apps = list_launchable_apps();
        assert!(!apps.is_empty());
        assert!(apps
            .iter()
            .any(|a| VoiceRouting::normalize(&a.name) == "notepad"));
        clear_launchable_apps_cache();
    }
}
