//! Opt-in macOS Accessibility (`AXUIElement`) context capture and Edit Mode selection reader.
//!
//! Strict privacy & safety invariants:
//! - NEVER takes screenshots.
//! - Hard-blocks `IsSecureEventInputEnabled()` and `AXSecureTextField`.
//! - Redacts raw window/control text in `Debug` output.
//! - Returns selected text inside `ZeroizingString` capped at `8_000` characters.

use std::fmt;

use yap_core::traits::{TargetSnapshot, ZeroizingString};
use zeroize::Zeroize;

/// Maximum length of the single-line prompt context summary (in Unicode scalar values).
pub const MAX_CONTEXT_SUMMARY_CHARS: usize = 240;

/// Maximum length of selected text captured for Edit Mode (in Unicode scalar values).
pub const MAX_SELECTED_TEXT_CHARS: usize = 8_000;

/// Lightweight non-sensitive metadata captured from the focused macOS AX element.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct UiAutomationContext {
    pub app_name: Option<String>,
    pub window_title: Option<String>,
    pub control_name: Option<String>,
    pub control_type: Option<String>,
}

impl fmt::Debug for UiAutomationContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiAutomationContext")
            .field("app_name", &self.app_name)
            .field("has_window_title", &self.window_title.is_some())
            .field(
                "window_title_len",
                &self.window_title.as_ref().map_or(0, String::len),
            )
            .field("has_control_name", &self.control_name.is_some())
            .field(
                "control_name_len",
                &self.control_name.as_ref().map_or(0, String::len),
            )
            .field("control_type", &self.control_type)
            .finish()
    }
}

impl UiAutomationContext {
    /// Formats a concise single-line context summary capped at 240 chars.
    #[must_use]
    pub fn to_prompt_summary(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::with_capacity(3);
        if let Some(app) = sanitize_inline(self.app_name.as_deref()) {
            parts.push(format!("App: {app}"));
        }
        if let Some(title) = sanitize_inline(self.window_title.as_deref()) {
            parts.push(format!("Window: {title}"));
        }
        let ctrl_name = sanitize_inline(self.control_name.as_deref());
        let ctrl_type = sanitize_inline(self.control_type.as_deref());
        match (ctrl_name, ctrl_type) {
            (Some(name), Some(kind)) => parts.push(format!("Field: {name} ({kind})")),
            (Some(name), None) => parts.push(format!("Field: {name}")),
            (None, Some(kind)) => parts.push(format!("Field: {kind}")),
            (None, None) => {}
        }
        if parts.is_empty() {
            return None;
        }
        let joined = parts.join("; ");
        Some(truncate_chars(&joined, MAX_CONTEXT_SUMMARY_CHARS))
    }
}

fn sanitize_inline(raw: Option<&str>) -> Option<String> {
    let text = raw?;
    let collapsed: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    text.chars().take(max_chars).collect()
}

/// Validates and caps raw selected text for Edit Mode (`8_000` chars max, `None` if whitespace-only).
#[must_use]
pub fn normalize_selected_text(mut raw: String) -> Option<ZeroizingString> {
    if raw.trim().is_empty() {
        raw.zeroize();
        return None;
    }
    if raw.chars().count() > MAX_SELECTED_TEXT_CHARS {
        let truncated: String = raw.chars().take(MAX_SELECTED_TEXT_CHARS).collect();
        raw.zeroize();
        return Some(ZeroizingString::new(truncated));
    }
    Some(ZeroizingString::new(raw))
}

fn snapshot_blocks_ax(snapshot: &TargetSnapshot) -> bool {
    snapshot.is_password_field || snapshot.is_elevated || snapshot.window_handle == 0
}

/// Result of a single macOS Accessibility probe run off the coordinator thread.
#[derive(Default)]
pub struct UiaSessionProbe {
    pub is_password_field: bool,
    pub selected_text: Option<ZeroizingString>,
    pub context_summary: Option<String>,
}

/// Runs one macOS `AXUIElement` probe to check `AXSecureTextField` / secure input and
/// optionally capture Edit Mode selected text and opt-in context metadata (zero screenshots).
#[must_use]
pub fn probe_focused_uia_session(
    snapshot: &TargetSnapshot,
    capture_selection: bool,
    capture_context: bool,
) -> UiaSessionProbe {
    if snapshot_blocks_ax(snapshot) {
        return UiaSessionProbe {
            is_password_field: snapshot.is_password_field,
            selected_text: None,
            context_summary: None,
        };
    }

    #[cfg(target_os = "macos")]
    {
        mac_impl::probe_session(snapshot, capture_selection, capture_context)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (capture_selection, capture_context);
        UiaSessionProbe::default()
    }
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use super::*;
    use std::ffi::{c_char, CStr};

    extern "C" {
        fn yap_mac_probe_ax_session(
            pid: i32,
            capture_selection: bool,
            capture_context: bool,
            out_is_password: *mut bool,
            out_selected: *mut *mut c_char,
            out_app: *mut *mut c_char,
            out_window: *mut *mut c_char,
            out_control: *mut *mut c_char,
            out_role: *mut *mut c_char,
        );
        fn yap_mac_free_cstr(ptr: *mut c_char);
    }

    unsafe fn take_cstr(ptr: *mut c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        yap_mac_free_cstr(ptr);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub(super) fn probe_session(
        snapshot: &TargetSnapshot,
        capture_selection: bool,
        capture_context: bool,
    ) -> UiaSessionProbe {
        let pid = snapshot.window_handle as i32;
        let mut is_password = false;
        let mut selected_ptr: *mut c_char = std::ptr::null_mut();
        let mut app_ptr: *mut c_char = std::ptr::null_mut();
        let mut win_ptr: *mut c_char = std::ptr::null_mut();
        let mut ctrl_ptr: *mut c_char = std::ptr::null_mut();
        let mut role_ptr: *mut c_char = std::ptr::null_mut();

        // SAFETY: Valid writable stack pointers matching the C ABI signature.
        unsafe {
            yap_mac_probe_ax_session(
                pid,
                capture_selection,
                capture_context,
                &mut is_password,
                &mut selected_ptr,
                &mut app_ptr,
                &mut win_ptr,
                &mut ctrl_ptr,
                &mut role_ptr,
            );
            let selected_raw = take_cstr(selected_ptr);
            let app_name = take_cstr(app_ptr);
            let window_title = take_cstr(win_ptr);
            let control_name = take_cstr(ctrl_ptr);
            let control_type = take_cstr(role_ptr);

            if is_password {
                return UiaSessionProbe {
                    is_password_field: true,
                    selected_text: None,
                    context_summary: None,
                };
            }

            let selected_text = if capture_selection {
                selected_raw.and_then(normalize_selected_text)
            } else {
                None
            };

            let context_summary = if capture_context {
                UiAutomationContext {
                    app_name,
                    window_title,
                    control_name,
                    control_type,
                }
                .to_prompt_summary()
            } else {
                None
            };

            UiaSessionProbe {
                is_password_field: false,
                selected_text,
                context_summary,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_password_and_zero_handle_snapshots() {
        let pwd = TargetSnapshot {
            window_handle: 123,
            is_password_field: true,
            ..TargetSnapshot::default()
        };
        let probe = probe_focused_uia_session(&pwd, true, true);
        assert!(probe.is_password_field);
        assert!(probe.selected_text.is_none());
        assert!(probe.context_summary.is_none());

        let zero = TargetSnapshot::default();
        assert!(probe_focused_uia_session(&zero, true, true)
            .context_summary
            .is_none());
    }

    #[test]
    fn debug_redacts_window_and_control_text_and_caps_selected_text() {
        let ctx = UiAutomationContext {
            app_name: Some("Safari".into()),
            window_title: Some("Private Document Title".into()),
            control_name: Some("Secret Field".into()),
            control_type: Some("AXTextField".into()),
        };
        let dbg = format!("{ctx:?}");
        assert!(!dbg.contains("Private Document Title"));
        assert!(!dbg.contains("Secret Field"));

        let summary = ctx.to_prompt_summary().unwrap();
        assert!(summary.contains("App: Safari"));
        assert!(summary.len() <= MAX_CONTEXT_SUMMARY_CHARS);

        assert!(normalize_selected_text("   \n\t ".into()).is_none());
        let huge = "a".repeat(MAX_SELECTED_TEXT_CHARS + 500);
        let capped = normalize_selected_text(huge).unwrap();
        assert_eq!(capped.as_str().chars().count(), MAX_SELECTED_TEXT_CHARS);
    }
}
