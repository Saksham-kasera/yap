//! Safe macOS text insertion (`MacTextInserter`) via `NSPasteboard` + `CGEventPost` `Cmd+V`.
//!
//! Enforces ordered macOS safety gates:
//! 1. Password-field hard block (`IsSecureEventInputEnabled()` + `AXSecureTextField`).
//! 2. Foreground focus-change check (copies to clipboard instead of pasting into wrong app).
//! 3. Multi-item `NSPasteboard` backup (bounded, zeroized on drop) -> transient UTF-8 write ->
//!    modifier release wait -> `Cmd+V` -> 450 ms safe restore guarded by `changeCount`.
//! 4. Unicode `CGEventKeyboardSetUnicodeString` fallback if clipboard write fails.

use std::fmt;
use std::time::Duration;

use yap_core::traits::{InsertionOutcome, TargetSnapshot, TextInserter, YapError};
use zeroize::Zeroize;

/// Decision from the pasteboard `changeCount` guard before restoring a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardRestoreDecision {
    Restore,
    SkipUserModified,
}

/// Configuration for `MacTextInserter` timing and clipboard-history behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertionConfig {
    pub clipboard_restore_delay: Duration,
    pub modifier_poll_attempts: u32,
    pub modifier_poll_interval: Duration,
    pub modifier_settle_delay: Duration,
    pub enter_delay: Duration,
    pub keep_in_clipboard_history: bool,
}

impl Default for InsertionConfig {
    fn default() -> Self {
        Self {
            clipboard_restore_delay: Duration::from_millis(450),
            modifier_poll_attempts: 24,
            modifier_poll_interval: Duration::from_millis(25),
            modifier_settle_delay: Duration::from_millis(30),
            enter_delay: Duration::from_millis(80),
            keep_in_clipboard_history: false,
        }
    }
}

/// Redacted, zeroized-on-drop wrapper for a captured macOS pasteboard snapshot.
#[derive(Default)]
pub struct ClipboardSnapshot {
    entries: Vec<(String, Vec<u8>)>,
}

impl ClipboardSnapshot {
    #[must_use]
    pub fn format_count(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Drop for ClipboardSnapshot {
    fn drop(&mut self) {
        for (_, bytes) in &mut self.entries {
            bytes.zeroize();
        }
    }
}

impl fmt::Debug for ClipboardSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipboardSnapshot")
            .field("format_count", &self.entries.len())
            .finish()
    }
}

/// Checks whether the pasteboard `changeCount` is still identical to our write before restoring.
#[must_use]
pub fn should_restore_clipboard(
    expected_change_count: i64,
    current_change_count: i64,
) -> ClipboardRestoreDecision {
    if expected_change_count == current_change_count {
        ClipboardRestoreDecision::Restore
    } else {
        ClipboardRestoreDecision::SkipUserModified
    }
}

/// Ordered pre-insertion safety gate (password -> focus change -> elevated).
#[must_use]
pub fn evaluate_pre_insert_gate(
    snapshot: &TargetSnapshot,
    live_pid: isize,
    live_is_password: bool,
) -> Option<InsertionOutcome> {
    if snapshot.is_password_field || live_is_password {
        return Some(InsertionOutcome::BlockedPasswordField);
    }
    if snapshot.window_handle != 0 && live_pid != snapshot.window_handle {
        return Some(InsertionOutcome::FocusChangedCopiedToClipboard);
    }
    if snapshot.is_elevated {
        return Some(InsertionOutcome::ElevatedAppCopiedToClipboard);
    }
    None
}

/// Sends a synthetic `Cmd+Z` undo chord to the frontmost macOS application.
#[must_use]
pub fn send_undo_shortcut() -> bool {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn yap_mac_post_key_chord(keycode: u16, cmd: bool) -> bool;
        }
        const KVK_ANSI_Z: u16 = 0x06;
        // SAFETY: Posts a tagged Cmd+Z synthetic CGEvent chord.
        unsafe { yap_mac_post_key_chord(KVK_ANSI_Z, true) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Reads plain UTF-8 text from the general macOS pasteboard (zero logging).
#[must_use]
pub fn read_clipboard_unicode_text() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_char, CStr};
        extern "C" {
            fn yap_mac_pasteboard_read_utf8() -> *mut c_char;
            fn yap_mac_free_cstr(ptr: *mut c_char);
        }
        // SAFETY: Calls bridge read helper and frees returned C string once.
        unsafe {
            let ptr = yap_mac_pasteboard_read_utf8();
            if ptr.is_null() {
                return None;
            }
            let text = CStr::from_ptr(ptr).to_string_lossy().into_owned();
            yap_mac_free_cstr(ptr);
            Some(text)
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// macOS `TextInserter` backed by `NSPasteboard` + `CGEventPost` `Cmd+V`.
#[derive(Debug, Clone)]
pub struct MacTextInserter {
    config: InsertionConfig,
}

impl Default for MacTextInserter {
    fn default() -> Self {
        Self::new()
    }
}

impl MacTextInserter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            config: InsertionConfig::default(),
        }
    }

    #[must_use]
    pub fn with_config(config: InsertionConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub fn config(&self) -> &InsertionConfig {
        &self.config
    }

    /// Fast target snapshot for hotkey-down (captures frontmost app PID + secure-input check).
    #[must_use]
    pub fn snapshot_target_fast(&self) -> TargetSnapshot {
        #[cfg(target_os = "macos")]
        {
            mac_impl::capture_target_snapshot(false)
        }
        #[cfg(not(target_os = "macos"))]
        {
            TargetSnapshot::default()
        }
    }

    /// Copies text to `NSPasteboard` without scheduling a restore.
    pub fn copy_to_clipboard_only(&self, text: &str) -> Result<u32, YapError> {
        #[cfg(target_os = "macos")]
        {
            mac_impl::write_clipboard(text, !self.config.keep_in_clipboard_history)
                .map(|c| c as u32)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = text;
            Err(YapError::Unsupported(
                "macOS pasteboard insertion is only available on macOS".into(),
            ))
        }
    }

    /// Inserts text with optional original-app reactivation (OFF by default).
    pub fn insert_with_original_field_option(
        &self,
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
        original_field_enabled: bool,
    ) -> InsertionOutcome {
        #[cfg(target_os = "macos")]
        {
            if original_field_enabled
                && !snapshot.is_password_field
                && snapshot.window_handle > 0
                && mac_impl::live_foreground_pid() != snapshot.window_handle
            {
                let _ = crate::routing_mac::activate_window_for_routing(snapshot.window_handle);
                std::thread::sleep(Duration::from_millis(120));
            }
            mac_impl::perform_insert(text, snapshot, press_enter, &self.config)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (text, snapshot, press_enter, original_field_enabled);
            InsertionOutcome::Failed("macOS text insertion is only available on macOS".into())
        }
    }
}

impl TextInserter for MacTextInserter {
    fn snapshot_target(&self) -> TargetSnapshot {
        #[cfg(target_os = "macos")]
        {
            mac_impl::capture_target_snapshot(true)
        }
        #[cfg(not(target_os = "macos"))]
        {
            TargetSnapshot::default()
        }
    }

    fn insert(&self, text: &str, snapshot: &TargetSnapshot) -> InsertionOutcome {
        self.insert_with_options(text, snapshot, false)
    }

    fn insert_with_options(
        &self,
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
    ) -> InsertionOutcome {
        #[cfg(target_os = "macos")]
        {
            mac_impl::perform_insert(text, snapshot, press_enter, &self.config)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (text, snapshot, press_enter);
            InsertionOutcome::Failed("macOS text insertion is only available on macOS".into())
        }
    }
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use super::*;
    use std::ffi::{c_char, c_void, CStr, CString};
    use std::thread;

    const KVK_ANSI_V: u16 = 0x09;
    const KVK_RETURN: u16 = 0x24;

    extern "C" {
        fn yap_mac_foreground_app(
            out_pid: *mut i32,
            out_name_buf: *mut c_char,
            out_name_cap: usize,
        ) -> bool;
        fn yap_mac_is_secure_input_or_password(pid: i32) -> bool;
        fn yap_mac_pasteboard_snapshot(out_count: *mut usize) -> *mut c_void;
        fn yap_mac_pasteboard_snapshot_free(snapshot_ptr: *mut c_void);
        fn yap_mac_pasteboard_restore(snapshot_ptr: *mut c_void, expected_change_count: i64);
        fn yap_mac_pasteboard_write_utf8(text_utf8: *const c_char, mark_transient: bool) -> i64;
        fn yap_mac_pasteboard_change_count() -> i64;
        fn yap_mac_any_modifier_down() -> bool;
        fn yap_mac_post_key_chord(keycode: u16, cmd: bool) -> bool;
        fn yap_mac_type_unicode_utf16(units: *const u16, len: usize) -> bool;
    }

    struct PasteboardGuard(*mut c_void);

    // SAFETY: `NSMutableArray` snapshot is owned exclusively and freed by the bridge.
    unsafe impl Send for PasteboardGuard {}

    impl Drop for PasteboardGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { yap_mac_pasteboard_snapshot_free(self.0) };
                self.0 = std::ptr::null_mut();
            }
        }
    }

    pub(super) fn live_foreground_pid() -> isize {
        let mut pid: i32 = 0;
        let ok = unsafe { yap_mac_foreground_app(&mut pid, std::ptr::null_mut(), 0) };
        if ok && pid > 0 {
            pid as isize
        } else {
            0
        }
    }

    pub(super) fn capture_target_snapshot(check_ax_password: bool) -> TargetSnapshot {
        let mut pid: i32 = 0;
        let mut name_buf = [0u8; 128];
        let ok = unsafe {
            yap_mac_foreground_app(
                &mut pid,
                name_buf.as_mut_ptr().cast::<c_char>(),
                name_buf.len(),
            )
        };
        if !ok || pid <= 0 {
            return TargetSnapshot::default();
        }
        let process_name = {
            let cstr = unsafe { CStr::from_ptr(name_buf.as_ptr().cast::<c_char>()) };
            let s = cstr.to_string_lossy().into_owned();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        };
        let is_password_field = if check_ax_password {
            unsafe { yap_mac_is_secure_input_or_password(pid) }
        } else {
            false
        };
        TargetSnapshot {
            window_handle: pid as isize,
            process_id: pid as u32,
            process_name,
            is_password_field,
            is_elevated: false,
        }
    }

    pub(super) fn write_clipboard(text: &str, mark_transient: bool) -> Result<i64, YapError> {
        let c_text = CString::new(text)
            .map_err(|_| YapError::InvalidResponse("Text contained interior NUL byte".into()))?;
        let change_count =
            unsafe { yap_mac_pasteboard_write_utf8(c_text.as_ptr(), mark_transient) };
        Ok(change_count)
    }

    fn wait_for_modifiers_released(config: &InsertionConfig) {
        for _ in 0..config.modifier_poll_attempts {
            if !unsafe { yap_mac_any_modifier_down() } {
                break;
            }
            thread::sleep(config.modifier_poll_interval);
        }
        if !config.modifier_settle_delay.is_zero() {
            thread::sleep(config.modifier_settle_delay);
        }
    }

    pub(super) fn perform_insert(
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
        config: &InsertionConfig,
    ) -> InsertionOutcome {
        if text.is_empty() {
            return InsertionOutcome::Failed("Cannot insert empty text".into());
        }

        let live_pid = live_foreground_pid();
        let live_is_password = unsafe { yap_mac_is_secure_input_or_password(live_pid as i32) };

        if let Some(outcome) = evaluate_pre_insert_gate(snapshot, live_pid, live_is_password) {
            if matches!(outcome, InsertionOutcome::FocusChangedCopiedToClipboard) {
                let _ = write_clipboard(text, false);
            }
            return outcome;
        }

        let mut saved_count: usize = 0;
        let saved_ptr = unsafe { yap_mac_pasteboard_snapshot(&mut saved_count) };
        let saved = PasteboardGuard(saved_ptr);

        match write_clipboard(text, !config.keep_in_clipboard_history) {
            Ok(expected_change_count) => {
                wait_for_modifiers_released(config);
                let pasted = unsafe { yap_mac_post_key_chord(KVK_ANSI_V, true) };
                if pasted {
                    if press_enter {
                        thread::sleep(config.enter_delay);
                        let _ = unsafe { yap_mac_post_key_chord(KVK_RETURN, false) };
                    }
                    let restore_delay = config.clipboard_restore_delay;
                    thread::spawn(move || {
                        thread::sleep(restore_delay);
                        let current = unsafe { yap_mac_pasteboard_change_count() };
                        if should_restore_clipboard(expected_change_count, current)
                            == ClipboardRestoreDecision::Restore
                        {
                            unsafe { yap_mac_pasteboard_restore(saved.0, expected_change_count) };
                        }
                        drop(saved);
                    });
                    InsertionOutcome::InsertedViaClipboard
                } else {
                    // Fallback to direct Unicode typing via CGEventKeyboardSetUnicodeString.
                    let units: Vec<u16> = text.encode_utf16().collect();
                    wait_for_modifiers_released(config);
                    if unsafe { yap_mac_type_unicode_utf16(units.as_ptr(), units.len()) } {
                        if press_enter {
                            thread::sleep(config.enter_delay);
                            let _ = unsafe { yap_mac_post_key_chord(KVK_RETURN, false) };
                        }
                        InsertionOutcome::InsertedViaUnicodeTyping
                    } else {
                        InsertionOutcome::Failed(
                            "Enable Accessibility permission for Yap in System Settings to paste text.".into(),
                        )
                    }
                }
            }
            Err(_) => {
                let units: Vec<u16> = text.encode_utf16().collect();
                wait_for_modifiers_released(config);
                if unsafe { yap_mac_type_unicode_utf16(units.as_ptr(), units.len()) } {
                    InsertionOutcome::InsertedViaUnicodeTyping
                } else {
                    InsertionOutcome::Failed("Failed to write to macOS pasteboard".into())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasteboard_restore_guard_checks_change_count() {
        assert_eq!(
            should_restore_clipboard(42, 42),
            ClipboardRestoreDecision::Restore
        );
        assert_eq!(
            should_restore_clipboard(42, 43),
            ClipboardRestoreDecision::SkipUserModified
        );
    }

    #[test]
    fn pre_insert_gate_blocks_passwords_before_focus_change() {
        let pwd = TargetSnapshot {
            window_handle: 100,
            is_password_field: true,
            ..TargetSnapshot::default()
        };
        assert_eq!(
            evaluate_pre_insert_gate(&pwd, 999, false),
            Some(InsertionOutcome::BlockedPasswordField)
        );

        let normal = TargetSnapshot {
            window_handle: 100,
            ..TargetSnapshot::default()
        };
        assert_eq!(
            evaluate_pre_insert_gate(&normal, 100, true),
            Some(InsertionOutcome::BlockedPasswordField)
        );
        assert_eq!(
            evaluate_pre_insert_gate(&normal, 200, false),
            Some(InsertionOutcome::FocusChangedCopiedToClipboard)
        );
        assert_eq!(evaluate_pre_insert_gate(&normal, 100, false), None);
    }
}
