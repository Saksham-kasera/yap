//! Opt-in Windows UI Automation context capture and Edit Mode selected-text reader.
//!
//! Strict privacy & safety invariants:
//! - NEVER takes screenshots.
//! - Hard-blocks password fields (`TargetSnapshot::is_password_field`, Win32 `ES_PASSWORD`,
//!   and UI Automation `CurrentIsPassword == true`).
//! - Hard-blocks elevated (UIPI) windows and zero `HWND` targets.
//! - Redacts raw window/control text in `Debug` output so metadata never enters logs.
//! - Returns selected text inside `ZeroizingString` capped at `8_000` characters.

use std::fmt;

use yap_core::traits::{TargetSnapshot, ZeroizingString};
use zeroize::Zeroize;

/// Maximum length of the single-line prompt context summary (in Unicode scalar values).
pub const MAX_CONTEXT_SUMMARY_CHARS: usize = 240;

/// Maximum length of selected text captured for Phase 6 Edit Mode (in Unicode scalar values).
pub const MAX_SELECTED_TEXT_CHARS: usize = 8_000;

/// Lightweight non-sensitive metadata captured from the focused Windows control via UIA.
///
/// `Debug` intentionally redacts `window_title` and `control_name` so user content never logs.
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
    /// Formats a concise single-line context summary for cleanup/edit prompts, capped at 240 chars.
    ///
    /// Returns `None` if no non-empty metadata fields are present.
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

fn snapshot_blocks_uia(snapshot: &TargetSnapshot) -> bool {
    snapshot.is_password_field || snapshot.is_elevated || snapshot.window_handle == 0
}

/// Result of a single-COM-session UI Automation probe run off the coordinator thread.
#[derive(Default)]
pub struct UiaSessionProbe {
    pub is_password_field: bool,
    pub selected_text: Option<ZeroizingString>,
    pub context_summary: Option<String>,
}

/// Runs **one** UI Automation COM session to check `CurrentIsPassword` and optionally capture
/// Edit Mode selected text and opt-in context metadata (never takes screenshots).
#[must_use]
pub fn probe_focused_uia_session(
    snapshot: &TargetSnapshot,
    capture_selection: bool,
    capture_context: bool,
) -> UiaSessionProbe {
    if snapshot_blocks_uia(snapshot) {
        return UiaSessionProbe {
            is_password_field: snapshot.is_password_field,
            selected_text: None,
            context_summary: None,
        };
    }

    #[cfg(windows)]
    {
        win_impl::probe_session(snapshot, capture_selection, capture_context)
    }
    #[cfg(not(windows))]
    {
        let _ = (capture_selection, capture_context);
        UiaSessionProbe::default()
    }
}

/// Captures lightweight app/window/control metadata for the currently focused UI Automation element.
///
/// Hard-returns `None` on password fields, elevated windows, zero `HWND`, or UIA `CurrentIsPassword`.
/// Never takes screenshots.
#[must_use]
pub fn capture_focused_uia_context(snapshot: &TargetSnapshot) -> Option<UiAutomationContext> {
    if snapshot_blocks_uia(snapshot) {
        return None;
    }

    #[cfg(windows)]
    {
        win_impl::capture_context(snapshot)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Captures currently highlighted text in the focused control for Phase 6 Edit Mode.
///
/// Uses UI Automation `TextPattern::GetSelection()` with an `EM_GETSEL` + `WM_GETTEXT` fallback
/// on classic non-`ES_PASSWORD` Win32 Edit controls. Hard-returns `None` on password fields,
/// elevated windows, zero `HWND`, UIA `CurrentIsPassword`, or empty/whitespace-only selections.
/// Output is capped at `8_000` characters inside `ZeroizingString`.
#[must_use]
pub fn capture_selected_text(snapshot: &TargetSnapshot) -> Option<ZeroizingString> {
    if snapshot_blocks_uia(snapshot) {
        return None;
    }

    #[cfg(windows)]
    {
        win_impl::capture_selection(snapshot)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;

    use windows::Win32::Foundation::{HWND, LPARAM, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WPARAM};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationTextPattern, UIA_TextPatternId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetGUIThreadInfo, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, SendMessageTimeoutW, ES_PASSWORD, GUITHREADINFO, GWL_STYLE,
        SMTO_ABORTIFHUNG, WM_GETTEXT, WM_GETTEXTLENGTH,
    };

    use crate::power::process_name_for_pid;

    /// Win32 classic Edit control message to query selection `(start, end)`.
    const EM_GETSEL: u32 = 0x00B0;
    /// Safety cap on `WM_GETTEXT` UTF-16 buffer allocation (256 KiB of UTF-16 code units).
    const MAX_EDIT_CONTROL_UTF16_LEN: usize = 131_072;

    struct ComGuard {
        should_uninitialize: bool,
    }

    impl ComGuard {
        fn init() -> Option<Self> {
            // SAFETY: Initializes COM on the current thread for UI Automation queries.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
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

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninitialize {
                // SAFETY: Matches a successful `CoInitializeEx` on this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    fn focused_child_hwnd(top_hwnd: HWND) -> HWND {
        if top_hwnd.0.is_null() {
            return top_hwnd;
        }
        // SAFETY: Queries thread owning `top_hwnd`.
        let thread_id = unsafe { GetWindowThreadProcessId(top_hwnd, None) };
        if thread_id != 0 {
            let mut gui = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: `gui.cbSize` is initialized to the exact struct size.
            if unsafe { GetGUIThreadInfo(thread_id, &mut gui) }.is_ok()
                && !gui.hwndFocus.0.is_null()
            {
                return gui.hwndFocus;
            }
        }
        top_hwnd
    }

    fn has_es_password_style(hwnd: HWND) -> bool {
        if hwnd.0.is_null() {
            return false;
        }
        // SAFETY: Reading `GWL_STYLE` on a valid Win32 HWND is safe.
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        (style & ES_PASSWORD as u32) != 0
    }

    fn read_window_title(hwnd: HWND) -> Option<String> {
        if hwnd.0.is_null() {
            return None;
        }
        // SAFETY: Queries title length and copies UTF-16 characters into bounded `buf`.
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).saturating_add(1).min(512)];
        let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if copied <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        sanitize_inline(Some(&title))
    }

    fn control_type_label(control_type_id: i32) -> Option<String> {
        // Standard Win32 UIA ControlType IDs (`UIA_*ControlTypeId`).
        let label = match control_type_id {
            50004 => "Edit",
            50030 => "Document",
            50003 => "ComboBox",
            50020 => "Text",
            50000 => "Button",
            50008 => "List",
            50007 => "ListItem",
            50018 => "Tab",
            50019 => "TabItem",
            50025 => "Custom",
            50026 => "Group",
            50032 => "Window",
            50033 => "Pane",
            _ => return None,
        };
        Some(label.to_owned())
    }

    pub(super) fn capture_context(snapshot: &TargetSnapshot) -> Option<UiAutomationContext> {
        let hwnd = HWND(snapshot.window_handle as *mut c_void);
        let focus_hwnd = focused_child_hwnd(hwnd);
        if has_es_password_style(hwnd) || has_es_password_style(focus_hwnd) {
            return None;
        }

        let app_name = snapshot
            .process_name
            .clone()
            .or_else(|| process_name_for_pid(snapshot.process_id));
        let window_title = read_window_title(hwnd);

        let mut control_name = None;
        let mut control_type = None;

        if let Some(_com) = ComGuard::init() {
            // SAFETY: COM is initialized; `CUIAutomation` is an in-proc COM class.
            if let Ok(automation) = unsafe {
                CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            } {
                if let Ok(focused) = unsafe { automation.GetFocusedElement() } {
                    // Hard password block: never return any context if UIA flags a password control.
                    if unsafe { focused.CurrentIsPassword() }
                        .map(|b| b.as_bool())
                        .unwrap_or(false)
                    {
                        return None;
                    }

                    if let Ok(name_bstr) = unsafe { focused.CurrentName() } {
                        let s = String::from_utf16_lossy(&name_bstr);
                        control_name = sanitize_inline(Some(&s));
                    }
                    if let Ok(ct) = unsafe { focused.CurrentControlType() } {
                        control_type = control_type_label(ct.0);
                    }
                }
            }
        }

        let ctx = UiAutomationContext {
            app_name,
            window_title,
            control_name,
            control_type,
        };

        if ctx.app_name.is_none()
            && ctx.window_title.is_none()
            && ctx.control_name.is_none()
            && ctx.control_type.is_none()
        {
            None
        } else {
            Some(ctx)
        }
    }

    fn capture_selection_via_uia() -> Result<Option<ZeroizingString>, ()> {
        let Some(_com) = ComGuard::init() else {
            return Ok(None);
        };

        // SAFETY: COM is initialized; `CUIAutomation` is an in-proc COM class.
        let Ok(automation) = (unsafe {
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        }) else {
            return Ok(None);
        };

        let Ok(focused) = (unsafe { automation.GetFocusedElement() }) else {
            return Ok(None);
        };

        // Hard password block: signal `Err(())` so caller does NOT fall back to Win32 `WM_GETTEXT`.
        if unsafe { focused.CurrentIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(false)
        {
            return Err(());
        }

        let Ok(text_pattern) =
            (unsafe { focused.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) })
        else {
            return Ok(None);
        };

        let Ok(selection) = (unsafe { text_pattern.GetSelection() }) else {
            return Ok(None);
        };

        let Ok(count) = (unsafe { selection.Length() }) else {
            return Ok(None);
        };
        if count <= 0 {
            return Ok(None);
        }

        let mut combined = String::new();
        for idx in 0..count {
            let Ok(range) = (unsafe { selection.GetElement(idx) }) else {
                continue;
            };
            let remaining = MAX_SELECTED_TEXT_CHARS.saturating_sub(combined.chars().count());
            if remaining == 0 {
                break;
            }
            if let Ok(bstr) = unsafe { range.GetText(remaining as i32) } {
                let piece = String::from_utf16_lossy(&bstr);
                if !piece.is_empty() {
                    combined.push_str(&piece);
                }
            }
        }

        Ok(normalize_selected_text(combined))
    }

    fn capture_selection_via_win32_edit(focus_hwnd: HWND) -> Option<ZeroizingString> {
        if focus_hwnd.0.is_null() || has_es_password_style(focus_hwnd) {
            return None;
        }

        let mut start: u32 = 0;
        let mut end: u32 = 0;
        let mut sel_res: usize = 0;
        // SAFETY: `EM_GETSEL` writes 32-bit start/end UTF-16 offsets; timeout prevents hanging.
        let sel_ok = unsafe {
            SendMessageTimeoutW(
                focus_hwnd,
                EM_GETSEL,
                WPARAM((&mut start as *mut u32) as usize),
                LPARAM((&mut end as *mut u32) as isize),
                SMTO_ABORTIFHUNG,
                120,
                Some(&mut sel_res),
            )
        };
        if sel_ok.0 == 0 || end <= start {
            return None;
        }

        // SAFETY: Queries total UTF-16 text length of the classic Edit control with timeout.
        let mut total_len_res: usize = 0;
        let len_ok = unsafe {
            SendMessageTimeoutW(
                focus_hwnd,
                WM_GETTEXTLENGTH,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                120,
                Some(&mut total_len_res),
            )
        };
        let total_len = total_len_res as isize;
        if len_ok.0 == 0 || total_len <= 0 || (total_len as usize) > MAX_EDIT_CONTROL_UTF16_LEN {
            return None;
        }
        let buf_len = (total_len as usize).saturating_add(1);
        let mut wide = vec![0u16; buf_len];

        // SAFETY: `wide` has capacity `buf_len` UTF-16 code units; timeout prevents hung-window stalls.
        let mut copied_res: usize = 0;
        let get_ok = unsafe {
            SendMessageTimeoutW(
                focus_hwnd,
                WM_GETTEXT,
                WPARAM(buf_len),
                LPARAM(wide.as_mut_ptr() as isize),
                SMTO_ABORTIFHUNG,
                120,
                Some(&mut copied_res),
            )
        };

        let copied = copied_res as isize;
        if get_ok.0 == 0 || copied <= 0 {
            wide.zeroize();
            return None;
        }

        let copied_usize = (copied as usize).min(wide.len());
        let sel_start = (start as usize).min(copied_usize);
        let sel_end = (end as usize).min(copied_usize);
        let result = if sel_end > sel_start {
            let text = String::from_utf16_lossy(&wide[sel_start..sel_end]);
            normalize_selected_text(text)
        } else {
            None
        };

        wide.zeroize();
        result
    }

    pub(super) fn probe_session(
        snapshot: &TargetSnapshot,
        capture_selection: bool,
        capture_context: bool,
    ) -> UiaSessionProbe {
        let hwnd = HWND(snapshot.window_handle as *mut c_void);
        let focus_hwnd = focused_child_hwnd(hwnd);
        if has_es_password_style(hwnd) || has_es_password_style(focus_hwnd) {
            return UiaSessionProbe {
                is_password_field: true,
                selected_text: None,
                context_summary: None,
            };
        }

        let mut selected_text = None;
        let mut control_name = None;
        let mut control_type = None;
        let mut uia_answered_selection = false;

        if let Some(_com) = ComGuard::init() {
            if let Ok(automation) = unsafe {
                CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            } {
                if let Ok(focused) = unsafe { automation.GetFocusedElement() } {
                    if unsafe { focused.CurrentIsPassword() }
                        .map(|b| b.as_bool())
                        .unwrap_or(false)
                    {
                        return UiaSessionProbe {
                            is_password_field: true,
                            selected_text: None,
                            context_summary: None,
                        };
                    }

                    if capture_context {
                        if let Ok(name_bstr) = unsafe { focused.CurrentName() } {
                            let s = String::from_utf16_lossy(&name_bstr);
                            control_name = sanitize_inline(Some(&s));
                        }
                        if let Ok(ct) = unsafe { focused.CurrentControlType() } {
                            control_type = control_type_label(ct.0);
                        }
                    }

                    if capture_selection {
                        uia_answered_selection = true;
                        if let Ok(text_pattern) = unsafe {
                            focused
                                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                        } {
                            if let Ok(selection) = unsafe { text_pattern.GetSelection() } {
                                if let Ok(count) = unsafe { selection.Length() } {
                                    if count > 0 {
                                        let mut combined = String::new();
                                        for idx in 0..count {
                                            let Ok(range) = (unsafe { selection.GetElement(idx) })
                                            else {
                                                continue;
                                            };
                                            let remaining = MAX_SELECTED_TEXT_CHARS
                                                .saturating_sub(combined.chars().count());
                                            if remaining == 0 {
                                                break;
                                            }
                                            if let Ok(bstr) =
                                                unsafe { range.GetText(remaining as i32) }
                                            {
                                                let piece = String::from_utf16_lossy(&bstr);
                                                if !piece.is_empty() {
                                                    combined.push_str(&piece);
                                                }
                                            }
                                        }
                                        selected_text = normalize_selected_text(combined);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if capture_selection && selected_text.is_none() && !uia_answered_selection {
            selected_text = capture_selection_via_win32_edit(focus_hwnd);
        }

        let context_summary = if capture_context {
            let app_name = snapshot
                .process_name
                .clone()
                .or_else(|| process_name_for_pid(snapshot.process_id));
            let window_title = read_window_title(hwnd);
            let ctx = UiAutomationContext {
                app_name,
                window_title,
                control_name,
                control_type,
            };
            ctx.to_prompt_summary()
        } else {
            None
        };

        UiaSessionProbe {
            is_password_field: false,
            selected_text,
            context_summary,
        }
    }

    pub(super) fn capture_selection(snapshot: &TargetSnapshot) -> Option<ZeroizingString> {
        let hwnd = HWND(snapshot.window_handle as *mut c_void);
        let focus_hwnd = focused_child_hwnd(hwnd);
        if has_es_password_style(hwnd) || has_es_password_style(focus_hwnd) {
            return None;
        }

        match capture_selection_via_uia() {
            Ok(Some(selected)) => Some(selected),
            Ok(None) => capture_selection_via_win32_edit(focus_hwnd),
            Err(()) => None, // UIA confirmed password field -> hard stop, never fallback!
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_window_title_and_control_name() {
        let ctx = UiAutomationContext {
            app_name: Some("Code.exe".into()),
            window_title: Some("SECRET_BANK_ACCOUNT_12345.rs - Visual Studio Code".into()),
            control_name: Some("PRIVATE_TEXTAREA_CONTENT".into()),
            control_type: Some("Edit".into()),
        };
        let debug = format!("{ctx:?}");
        assert!(debug.contains("Code.exe"));
        assert!(debug.contains("Edit"));
        assert!(!debug.contains("SECRET_BANK_ACCOUNT"));
        assert!(!debug.contains("PRIVATE_TEXTAREA_CONTENT"));
    }

    #[test]
    fn to_prompt_summary_formats_and_caps_at_240_chars() {
        let empty = UiAutomationContext::default();
        assert_eq!(empty.to_prompt_summary(), None);

        let ctx = UiAutomationContext {
            app_name: Some("Code.exe".into()),
            window_title: Some("main.rs\n\t-   Yap".into()),
            control_name: Some("Editor".into()),
            control_type: Some("Edit".into()),
        };
        assert_eq!(
            ctx.to_prompt_summary().as_deref(),
            Some("App: Code.exe; Window: main.rs - Yap; Field: Editor (Edit)")
        );

        let long_ctx = UiAutomationContext {
            app_name: Some("chrome.exe".into()),
            window_title: Some("A".repeat(400)),
            control_name: Some("Compose Body".into()),
            control_type: Some("Document".into()),
        };
        let summary = long_ctx
            .to_prompt_summary()
            .expect("long context should produce summary");
        assert_eq!(summary.chars().count(), MAX_CONTEXT_SUMMARY_CHARS);
    }

    #[test]
    fn capture_focused_uia_context_blocks_password_elevated_and_zero_hwnd() {
        let pw = TargetSnapshot {
            window_handle: 1234,
            process_id: 42,
            process_name: Some("chrome.exe".into()),
            is_password_field: true,
            is_elevated: false,
        };
        assert_eq!(capture_focused_uia_context(&pw), None);

        let elevated = TargetSnapshot {
            window_handle: 1234,
            process_id: 42,
            process_name: Some("powershell.exe".into()),
            is_password_field: false,
            is_elevated: true,
        };
        assert_eq!(capture_focused_uia_context(&elevated), None);

        let zero_hwnd = TargetSnapshot {
            window_handle: 0,
            process_id: 42,
            process_name: Some("notepad.exe".into()),
            is_password_field: false,
            is_elevated: false,
        };
        assert_eq!(capture_focused_uia_context(&zero_hwnd), None);
    }

    #[test]
    fn capture_selected_text_blocks_password_elevated_and_zero_hwnd() {
        let pw = TargetSnapshot {
            window_handle: 1234,
            process_id: 42,
            process_name: Some("chrome.exe".into()),
            is_password_field: true,
            is_elevated: false,
        };
        assert_eq!(capture_selected_text(&pw), None);

        let elevated = TargetSnapshot {
            window_handle: 1234,
            process_id: 42,
            process_name: Some("cmd.exe".into()),
            is_password_field: false,
            is_elevated: true,
        };
        assert_eq!(capture_selected_text(&elevated), None);

        let zero_hwnd = TargetSnapshot {
            window_handle: 0,
            process_id: 42,
            process_name: Some("notepad.exe".into()),
            is_password_field: false,
            is_elevated: false,
        };
        assert_eq!(capture_selected_text(&zero_hwnd), None);
    }

    #[test]
    fn normalize_selected_text_caps_at_8000_chars_and_rejects_whitespace() {
        assert_eq!(normalize_selected_text("   \n\t  ".into()), None);
        assert_eq!(normalize_selected_text(String::new()), None);

        let exact = normalize_selected_text("hello world".into()).expect("valid selection");
        assert_eq!(exact.as_str(), "hello world");

        let huge = "अ".repeat(MAX_SELECTED_TEXT_CHARS + 500);
        let capped = normalize_selected_text(huge).expect("capped selection");
        assert_eq!(capped.as_str().chars().count(), MAX_SELECTED_TEXT_CHARS);
    }
}
