//! Safe Windows text insertion (`WindowsTextInserter`).
//!
//! Enforces ordered Windows safety gates:
//! 1. Password-field hard block (UI Automation `CurrentIsPassword` + Win32 `ES_PASSWORD`).
//! 2. Foreground focus-change check (copies to clipboard instead of pasting into wrong app).
//! 3. Elevated / Admin app (UIPI) detection (never elevates; copies to clipboard).
//! 4. Multi-format clipboard snapshot -> UTF-16 write + Win+V history exclusion -> modifier
//!    release wait -> `SendInput` `Ctrl+V` (or `KEYEVENTF_UNICODE` fallback) -> 1.0 s safe
//!    restore guarded by `GetClipboardSequenceNumber()`.

use std::fmt;
use std::time::Duration;

use yap_core::traits::{InsertionOutcome, TargetSnapshot, TextInserter, YapError};
use zeroize::Zeroize;

/// Decision from the clipboard sequence-number guard before restoring a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardRestoreDecision {
    Restore,
    SkipUserModified,
}

/// Action element for Unicode `SendInput` fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnicodeKeyAction {
    /// A UTF-16 code unit key press or release (`KEYEVENTF_UNICODE`).
    CodeUnit { unit: u16, is_key_up: bool },
    /// A literal Enter (`VK_RETURN`) press or release for newlines.
    ReturnKey { is_key_up: bool },
}

/// Configuration for `WindowsTextInserter` timing and clipboard-history behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertionConfig {
    pub clipboard_restore_delay: Duration,
    pub clipboard_open_retries: u32,
    pub clipboard_retry_delay: Duration,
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
            clipboard_open_retries: 5,
            clipboard_retry_delay: Duration::from_millis(15),
            modifier_poll_attempts: 24,
            modifier_poll_interval: Duration::from_millis(25),
            modifier_settle_delay: Duration::from_millis(30),
            enter_delay: Duration::from_millis(80),
            keep_in_clipboard_history: false,
        }
    }
}

/// Captured snapshot of all HGLOBAL-backed Win32 clipboard formats.
///
/// `Debug` intentionally redacts payload bytes and `Drop` zeroizes saved bytes so
/// clipboard contents (which could include user passwords) never linger in RAM or logs.
#[derive(Clone, Default)]
pub struct ClipboardSnapshot {
    entries: Vec<(u32, Vec<u8>)>,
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

/// Encodes a UTF-8 string into UTF-16 code units (preserving surrogate pairs).
#[must_use]
pub fn encode_utf16_units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Encodes a UTF-8 string into a null-terminated UTF-16 buffer for `CF_UNICODETEXT`.
#[must_use]
pub fn encode_utf16_null_terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Builds the ordered `SendInput` event sequence for Unicode typing fallback, properly
/// pairing UTF-16 surrogate pairs (`[high_down, low_down, high_up, low_up]`).
#[must_use]
pub fn build_unicode_key_events(text: &str) -> Vec<UnicodeKeyAction> {
    let mut actions = Vec::with_capacity(text.len() * 2);
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            actions.push(UnicodeKeyAction::ReturnKey { is_key_up: false });
            actions.push(UnicodeKeyAction::ReturnKey { is_key_up: true });
            continue;
        }
        if ch == '\n' {
            actions.push(UnicodeKeyAction::ReturnKey { is_key_up: false });
            actions.push(UnicodeKeyAction::ReturnKey { is_key_up: true });
            continue;
        }

        let mut buf = [0u16; 2];
        let encoded = ch.encode_utf16(&mut buf);
        if encoded.len() == 2 {
            // Pair UTF-16 surrogates as [high_down, low_down, high_up, low_up] for Windows SendInput.
            actions.push(UnicodeKeyAction::CodeUnit {
                unit: encoded[0],
                is_key_up: false,
            });
            actions.push(UnicodeKeyAction::CodeUnit {
                unit: encoded[1],
                is_key_up: false,
            });
            actions.push(UnicodeKeyAction::CodeUnit {
                unit: encoded[0],
                is_key_up: true,
            });
            actions.push(UnicodeKeyAction::CodeUnit {
                unit: encoded[1],
                is_key_up: true,
            });
        } else {
            actions.push(UnicodeKeyAction::CodeUnit {
                unit: encoded[0],
                is_key_up: false,
            });
            actions.push(UnicodeKeyAction::CodeUnit {
                unit: encoded[0],
                is_key_up: true,
            });
        }
    }

    actions
}

/// Pure clipboard sequence guard: restores the saved clipboard ONLY when the current
/// Win32 clipboard sequence number matches the sequence recorded immediately after our write.
#[must_use]
pub fn should_restore_clipboard(
    expected_sequence: u32,
    current_sequence: u32,
) -> ClipboardRestoreDecision {
    if expected_sequence == current_sequence {
        ClipboardRestoreDecision::Restore
    } else {
        ClipboardRestoreDecision::SkipUserModified
    }
}

/// Returns `true` if a Win32 clipboard format ID uses an `HGLOBAL` memory block that is
/// safe to snapshot via `GlobalLock`/`GlobalSize` (excluding GDI handles like `CF_BITMAP`).
#[must_use]
pub fn is_hglobal_clipboard_format(format: u32) -> bool {
    const CF_BITMAP_ID: u32 = 2;
    const CF_METAFILEPICT_ID: u32 = 3;
    const CF_PALETTE_ID: u32 = 9;
    const CF_ENHMETAFILE_ID: u32 = 14;
    const CF_OWNERDISPLAY_ID: u32 = 0x0080;
    const CF_DSPBITMAP_ID: u32 = 0x0082;
    const CF_DSPMETAFILEPICT_ID: u32 = 0x0083;
    const CF_DSPENHMETAFILE_ID: u32 = 0x008E;

    !matches!(
        format,
        0 | CF_BITMAP_ID
            | CF_METAFILEPICT_ID
            | CF_PALETTE_ID
            | CF_ENHMETAFILE_ID
            | CF_OWNERDISPLAY_ID
            | CF_DSPBITMAP_ID
            | CF_DSPMETAFILEPICT_ID
            | CF_DSPENHMETAFILE_ID
    )
}

/// Pure gate deciding whether opt-in original-field insertion should attempt to restore
/// `snapshot.window_handle` before pasting.
#[must_use]
pub fn should_attempt_original_window_restore(
    snapshot: &TargetSnapshot,
    live_hwnd: isize,
    original_field_enabled: bool,
) -> bool {
    original_field_enabled
        && !snapshot.is_password_field
        && !snapshot.is_elevated
        && snapshot.window_handle != 0
        && live_hwnd != snapshot.window_handle
}

/// Evaluates the ordered pre-insertion safety gates (password -> focus change -> elevation).
///
/// Returns `Some(outcome)` when insertion must be blocked or redirected to clipboard-only,
/// or `None` when safe to proceed with clipboard backup + `Ctrl+V`.
#[must_use]
pub fn evaluate_pre_insert_gate(
    snapshot: &TargetSnapshot,
    live_hwnd: isize,
    live_is_password: bool,
    live_is_elevated: bool,
    allow_focus_change: bool,
) -> Option<InsertionOutcome> {
    if snapshot.is_password_field || live_is_password {
        return Some(InsertionOutcome::BlockedPasswordField);
    }
    if !allow_focus_change
        && snapshot.window_handle != 0
        && live_hwnd != 0
        && live_hwnd != snapshot.window_handle
    {
        return Some(InsertionOutcome::FocusChangedCopiedToClipboard);
    }
    if snapshot.is_elevated || live_is_elevated {
        return Some(InsertionOutcome::ElevatedAppCopiedToClipboard);
    }
    None
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use std::thread;

    use windows::core::w;
    use windows::Win32::Foundation::{
        CloseHandle, GlobalFree, ERROR_ACCESS_DENIED, HANDLE, HGLOBAL, HWND, RPC_E_CHANGED_MODE,
        S_FALSE, S_OK, WIN32_ERROR,
    };
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
        GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU,
        VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN,
        VK_SHIFT, VK_V,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW, GetWindowThreadProcessId, IsWindow,
        ES_PASSWORD, GUITHREADINFO, GWL_STYLE,
    };

    use crate::power::process_name_for_pid;

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0 .0.is_null() {
                // SAFETY: `self.0` is an owned Win32 kernel handle.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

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
                // Thread already initialized COM as STA; COM is usable, do NOT uninitialize it.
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

    struct ClipboardGuard;

    impl ClipboardGuard {
        fn open_with_retry(retries: u32, delay: Duration) -> Result<Self, YapError> {
            let attempts = retries.max(1);
            for attempt in 0..attempts {
                // SAFETY: Opening the clipboard with `None` associates it with the current task.
                if unsafe { OpenClipboard(None) }.is_ok() {
                    return Ok(Self);
                }
                if attempt + 1 < attempts {
                    thread::sleep(delay);
                }
            }
            Err(YapError::InsertionError(
                "failed to open Windows clipboard after retries".into(),
            ))
        }
    }

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            // SAFETY: Paired with a successful `OpenClipboard`.
            let _ = unsafe { CloseClipboard() };
        }
    }

    fn is_access_denied(err: &windows::core::Error) -> bool {
        WIN32_ERROR::from_error(err) == Some(ERROR_ACCESS_DENIED)
    }

    fn check_win32_es_password(foreground_hwnd: HWND) -> bool {
        if foreground_hwnd.0.is_null() {
            return false;
        }

        // SAFETY: Queries the thread owning `foreground_hwnd`.
        let thread_id = unsafe { GetWindowThreadProcessId(foreground_hwnd, None) };
        let mut focus_hwnd = foreground_hwnd;

        if thread_id != 0 {
            let mut gui_info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: `gui_info.cbSize` is initialized to the exact struct size.
            if unsafe { GetGUIThreadInfo(thread_id, &mut gui_info) }.is_ok()
                && !gui_info.hwndFocus.0.is_null()
            {
                focus_hwnd = gui_info.hwndFocus;
            }
        }

        // SAFETY: `focus_hwnd` is a valid HWND from Win32.
        let style = unsafe { GetWindowLongW(focus_hwnd, GWL_STYLE) } as u32;
        (style & ES_PASSWORD as u32) != 0
    }

    fn check_uia_is_password() -> bool {
        let _com = match ComGuard::init() {
            Some(c) => c,
            None => return false,
        };

        // SAFETY: COM is initialized on this thread; `CUIAutomation` is an in-proc COM class.
        let automation: IUIAutomation =
            match unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) } {
                Ok(a) => a,
                Err(_) => return false,
            };

        // SAFETY: Calls standard `IUIAutomation::GetFocusedElement` -> `CurrentIsPassword`.
        let focused = match unsafe { automation.GetFocusedElement() } {
            Ok(el) => el,
            Err(_) => return false,
        };

        // SAFETY: `focused` is a valid `IUIAutomationElement` COM reference.
        unsafe { focused.CurrentIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(false)
    }

    /// Detects whether `pid` belongs to an elevated (Administrator) process without ever
    /// requesting elevation. `ERROR_ACCESS_DENIED` from medium integrity implies elevated/protected.
    pub(super) fn is_process_elevated(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }

        // SAFETY: Only requests `PROCESS_QUERY_LIMITED_INFORMATION` (no admin needed).
        let proc_handle =
            match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                Ok(h) => HandleGuard(h),
                Err(err) => return is_access_denied(&err),
            };

        let mut token_raw = HANDLE::default();
        // SAFETY: `proc_handle.0` is an open process handle and `token_raw` is a valid out-pointer.
        if let Err(err) = unsafe { OpenProcessToken(proc_handle.0, TOKEN_QUERY, &mut token_raw) } {
            return is_access_denied(&err);
        }
        let token_handle = HandleGuard(token_raw);

        let mut elevation = TOKEN_ELEVATION::default();
        let mut return_len = 0u32;
        // SAFETY: `elevation` is sized to `size_of::<TOKEN_ELEVATION>()`.
        let ok = unsafe {
            GetTokenInformation(
                token_handle.0,
                TokenElevation,
                Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut return_len,
            )
        };

        ok.is_ok() && elevation.TokenIsElevated != 0
    }

    pub(super) fn capture_target_snapshot_fast() -> TargetSnapshot {
        // SAFETY: `GetForegroundWindow` is safe to call from any thread.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return TargetSnapshot::default();
        }

        let mut pid = 0u32;
        // SAFETY: `hwnd` is non-null and `pid` is a valid out-pointer.
        let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };

        TargetSnapshot {
            window_handle: hwnd.0 as isize,
            process_id: pid,
            process_name: process_name_for_pid(pid),
            is_password_field: check_win32_es_password(hwnd),
            is_elevated: is_process_elevated(pid),
        }
    }

    pub(super) fn capture_target_snapshot() -> TargetSnapshot {
        let mut snap = capture_target_snapshot_fast();
        if snap.window_handle != 0 && !snap.is_password_field {
            snap.is_password_field = check_uia_is_password();
        }
        snap
    }

    const MAX_CLIPBOARD_FORMAT_BYTES: usize = 4 * 1024 * 1024;
    const MAX_CLIPBOARD_TOTAL_BYTES: usize = 8 * 1024 * 1024;

    /// Snapshots HGLOBAL-backed formats currently on the open clipboard, skipping oversized
    /// payloads (`> 4 MiB` per format / `> 8 MiB` total) so clipboard backup stays instant.
    fn snapshot_open_clipboard() -> ClipboardSnapshot {
        let mut entries = Vec::new();
        let mut total_bytes = 0usize;
        let mut format = 0u32;

        loop {
            // SAFETY: Clipboard is currently open by this thread.
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            if !is_hglobal_clipboard_format(format) {
                continue;
            }

            // SAFETY: Clipboard is open; `GetClipboardData` returns a borrowed handle owned by Windows.
            let handle = match unsafe { GetClipboardData(format) } {
                Ok(h) if !h.0.is_null() => h,
                _ => continue,
            };

            let hglobal = HGLOBAL(handle.0);
            // SAFETY: `is_hglobal_clipboard_format` filtered out non-HGLOBAL GDI handles.
            let size = unsafe { GlobalSize(hglobal) };
            if size == 0 || size > MAX_CLIPBOARD_FORMAT_BYTES {
                continue;
            }
            if total_bytes.saturating_add(size) > MAX_CLIPBOARD_TOTAL_BYTES {
                if format == u32::from(CF_UNICODETEXT.0) {
                    // Always attempt to keep plain text under reasonable cap.
                } else {
                    break;
                }
            }

            // SAFETY: Locks the HGLOBAL while reading `size` bytes, then immediately unlocks.
            let ptr = unsafe { GlobalLock(hglobal) };
            if ptr.is_null() {
                continue;
            }
            let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) }.to_vec();
            let _ = unsafe { GlobalUnlock(hglobal) };

            total_bytes = total_bytes.saturating_add(bytes.len());
            entries.push((format, bytes));
        }

        ClipboardSnapshot { entries }
    }

    /// Allocates a `GMEM_MOVEABLE` HGLOBAL containing `bytes` and hands ownership to the open clipboard.
    fn set_open_clipboard_bytes(format: u32, bytes: &[u8]) -> Result<(), YapError> {
        let alloc_size = bytes.len().max(1);
        // SAFETY: Allocates movable global memory for Win32 clipboard transfer.
        let hglobal = unsafe { GlobalAlloc(GMEM_MOVEABLE, alloc_size) }.map_err(|_| {
            YapError::InsertionError("GlobalAlloc failed while writing clipboard".into())
        })?;

        // SAFETY: `hglobal` was just allocated with `alloc_size` bytes.
        let dest = unsafe { GlobalLock(hglobal) };
        if dest.is_null() {
            let _ = unsafe { GlobalFree(Some(hglobal)) };
            return Err(YapError::InsertionError(
                "GlobalLock failed while writing clipboard".into(),
            ));
        }

        // SAFETY: `dest` points to `alloc_size >= bytes.len()` writable bytes.
        unsafe {
            if bytes.is_empty() {
                ptr::write_bytes(dest.cast::<u8>(), 0, alloc_size);
            } else {
                ptr::copy_nonoverlapping(bytes.as_ptr(), dest.cast::<u8>(), bytes.len());
            }
            let _ = GlobalUnlock(hglobal);
        }

        // SAFETY: Clipboard is open; on success Windows takes ownership of `hglobal`.
        if unsafe { SetClipboardData(format, Some(HANDLE(hglobal.0))) }.is_err() {
            let _ = unsafe { GlobalFree(Some(hglobal)) };
            return Err(YapError::InsertionError(
                "SetClipboardData failed while writing clipboard".into(),
            ));
        }

        Ok(())
    }

    /// Writes `CF_UNICODETEXT` (and optionally Windows clipboard-history exclusion formats)
    /// to an already-open clipboard.
    fn write_open_clipboard_text(text: &str, exclude_history: bool) -> Result<(), YapError> {
        // SAFETY: Clipboard is currently open by this thread.
        unsafe { EmptyClipboard() }
            .map_err(|_| YapError::InsertionError("EmptyClipboard failed".into()))?;

        let utf16 = encode_utf16_null_terminated(text);
        let byte_slice =
            // SAFETY: Reinterprets `&[u16]` as its native little-endian byte representation on Windows.
            unsafe { std::slice::from_raw_parts(utf16.as_ptr().cast::<u8>(), utf16.len() * 2) };
        set_open_clipboard_bytes(u32::from(CF_UNICODETEXT.0), byte_slice)?;

        if exclude_history {
            let zero_dword = 0u32.to_ne_bytes();

            // SAFETY: Static UTF-16 format names for Windows Clipboard History / Cloud Clipboard exclusion.
            let fmt_exclude_monitor = unsafe {
                RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))
            };
            if fmt_exclude_monitor != 0 {
                let _ = set_open_clipboard_bytes(fmt_exclude_monitor, &zero_dword);
            }

            let fmt_can_history =
                unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) };
            if fmt_can_history != 0 {
                let _ = set_open_clipboard_bytes(fmt_can_history, &zero_dword);
            }

            let fmt_can_cloud =
                unsafe { RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")) };
            if fmt_can_cloud != 0 {
                let _ = set_open_clipboard_bytes(fmt_can_cloud, &zero_dword);
            }
        }

        Ok(())
    }

    pub(super) fn copy_only(text: &str, config: &InsertionConfig) -> Result<u32, YapError> {
        {
            let _guard = ClipboardGuard::open_with_retry(
                config.clipboard_open_retries,
                config.clipboard_retry_delay,
            )?;
            write_open_clipboard_text(text, !config.keep_in_clipboard_history)?;
        }
        // SAFETY: Reads the monotonic Win32 clipboard sequence counter.
        Ok(unsafe { GetClipboardSequenceNumber() })
    }

    fn wait_for_modifiers_released(config: &InsertionConfig) {
        const MODIFIER_VKS: [VIRTUAL_KEY; 11] = [
            VK_RCONTROL,
            VK_LCONTROL,
            VK_CONTROL,
            VK_RMENU,
            VK_LMENU,
            VK_MENU,
            VK_RSHIFT,
            VK_LSHIFT,
            VK_SHIFT,
            VK_RWIN,
            VK_LWIN,
        ];

        for _ in 0..config.modifier_poll_attempts {
            let any_down = MODIFIER_VKS.iter().any(|vk| {
                // SAFETY: `GetAsyncKeyState` returns a bitmask with high bit set when key is down.
                (unsafe { GetAsyncKeyState(i32::from(vk.0)) } as u16 & 0x8000) != 0
            });
            if !any_down {
                break;
            }
            thread::sleep(config.modifier_poll_interval);
        }

        if !config.modifier_settle_delay.is_zero() {
            thread::sleep(config.modifier_settle_delay);
        }
    }

    fn vk_input(vk: VIRTUAL_KEY, is_key_up: bool) -> INPUT {
        let flags = if is_key_up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send_ctrl_v() -> Result<(), YapError> {
        let inputs = [
            vk_input(VK_CONTROL, false),
            vk_input(VK_V, false),
            vk_input(VK_V, true),
            vk_input(VK_CONTROL, true),
        ];
        // SAFETY: `inputs` is a valid slice of Win32 `INPUT` structs.
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err(YapError::InsertionError(
                "SendInput failed to inject Ctrl+V (blocked by UIPI or OS)".into(),
            ));
        }
        Ok(())
    }

    fn send_return_key() -> Result<(), YapError> {
        let inputs = [vk_input(VK_RETURN, false), vk_input(VK_RETURN, true)];
        // SAFETY: `inputs` is a valid slice of Win32 `INPUT` structs.
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err(YapError::InsertionError(
                "SendInput failed to inject Enter key".into(),
            ));
        }
        Ok(())
    }

    fn send_unicode_typing(text: &str) -> Result<(), YapError> {
        let actions = build_unicode_key_events(text);
        if actions.is_empty() {
            return Ok(());
        }

        let inputs: Vec<INPUT> = actions
            .into_iter()
            .map(|action| match action {
                UnicodeKeyAction::CodeUnit { unit, is_key_up } => {
                    let flags = if is_key_up {
                        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                    } else {
                        KEYEVENTF_UNICODE
                    };
                    INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0),
                                wScan: unit,
                                dwFlags: flags,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    }
                }
                UnicodeKeyAction::ReturnKey { is_key_up } => vk_input(VK_RETURN, is_key_up),
            })
            .collect();

        // SAFETY: `inputs` is a valid slice of Win32 `INPUT` structs.
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err(YapError::InsertionError(
                "SendInput Unicode typing did not deliver all keystrokes".into(),
            ));
        }
        Ok(())
    }

    fn schedule_clipboard_restore(
        snapshot: ClipboardSnapshot,
        expected_seq: u32,
        config: InsertionConfig,
    ) {
        let _ = thread::Builder::new()
            .name("yap-clipboard-restore".into())
            .spawn(move || {
                thread::sleep(config.clipboard_restore_delay);

                // SAFETY: Reads the monotonic clipboard sequence counter.
                let current_seq = unsafe { GetClipboardSequenceNumber() };
                if should_restore_clipboard(expected_seq, current_seq)
                    != ClipboardRestoreDecision::Restore
                {
                    return;
                }

                let Ok(_guard) = ClipboardGuard::open_with_retry(
                    config.clipboard_open_retries,
                    config.clipboard_retry_delay,
                ) else {
                    return;
                };

                // Re-check sequence number after acquiring clipboard lock to close the TOCTOU window.
                let seq_after_open = unsafe { GetClipboardSequenceNumber() };
                if should_restore_clipboard(expected_seq, seq_after_open)
                    != ClipboardRestoreDecision::Restore
                {
                    return;
                }

                // SAFETY: Clipboard is open by this thread.
                if unsafe { EmptyClipboard() }.is_err() {
                    return;
                }

                for (format, bytes) in &snapshot.entries {
                    let _ = set_open_clipboard_bytes(*format, bytes);
                }
            });
    }

    pub(super) fn perform_insert_original_field(
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
        config: &InsertionConfig,
    ) -> InsertionOutcome {
        // 1. Hard password block before any window activation or clipboard access.
        if snapshot.is_password_field {
            return InsertionOutcome::BlockedPasswordField;
        }
        // 2. Hard UIPI elevation check: never attempt to activate or inject into elevated apps.
        if snapshot.is_elevated {
            return match copy_only(text, config) {
                Ok(_) => InsertionOutcome::ElevatedAppCopiedToClipboard,
                Err(e) => InsertionOutcome::Failed(e.to_string()),
            };
        }

        let live_before = capture_target_snapshot();
        if !should_attempt_original_window_restore(snapshot, live_before.window_handle, true) {
            return perform_insert(text, snapshot, press_enter, false, config);
        }

        let orig_hwnd = HWND(snapshot.window_handle as *mut c_void);
        // SAFETY: Validates the original HWND before touching it.
        if !unsafe { IsWindow(Some(orig_hwnd)) }.as_bool()
            || check_win32_es_password(orig_hwnd)
            || is_process_elevated(snapshot.process_id)
        {
            if check_win32_es_password(orig_hwnd) {
                return InsertionOutcome::BlockedPasswordField;
            }
            return match copy_only(text, config) {
                Ok(_) => InsertionOutcome::FocusChangedCopiedToClipboard,
                Err(e) => InsertionOutcome::Failed(e.to_string()),
            };
        }

        // Attempt to restore/activate original window cleanly; if focus doesn't land on it, copy instead.
        if !crate::routing_win::activate_window_for_routing(snapshot.window_handle) {
            return match copy_only(text, config) {
                Ok(_) => InsertionOutcome::FocusChangedCopiedToClipboard,
                Err(e) => InsertionOutcome::Failed(e.to_string()),
            };
        }

        // Re-verify password and elevation gates AFTER activation before pasting once.
        let live_after = capture_target_snapshot();
        if live_after.is_password_field {
            return InsertionOutcome::BlockedPasswordField;
        }
        if live_after.is_elevated {
            return match copy_only(text, config) {
                Ok(_) => InsertionOutcome::ElevatedAppCopiedToClipboard,
                Err(e) => InsertionOutcome::Failed(e.to_string()),
            };
        }
        if live_after.window_handle != snapshot.window_handle {
            return match copy_only(text, config) {
                Ok(_) => InsertionOutcome::FocusChangedCopiedToClipboard,
                Err(e) => InsertionOutcome::Failed(e.to_string()),
            };
        }

        // Single-shot clipboard + Ctrl+V paste with sticky anti-double-paste semantics:
        // once `send_ctrl_v` is attempted, never fall back to a second paste!
        wait_for_modifiers_released(config);

        let clipboard_prep: Result<(ClipboardSnapshot, u32), YapError> = (|| {
            let saved;
            {
                let _guard = ClipboardGuard::open_with_retry(
                    config.clipboard_open_retries,
                    config.clipboard_retry_delay,
                )?;
                saved = snapshot_open_clipboard();
                write_open_clipboard_text(text, !config.keep_in_clipboard_history)?;
            }
            let seq = unsafe { GetClipboardSequenceNumber() };
            Ok((saved, seq))
        })();

        match clipboard_prep {
            Ok((saved, written_seq)) => {
                if send_ctrl_v().is_err() {
                    schedule_clipboard_restore(saved, written_seq, config.clone());
                    // Sticky `Unverified` prevents callers from ever double-pasting after an attempted write.
                    return InsertionOutcome::Unverified;
                }
                if press_enter {
                    thread::sleep(config.enter_delay);
                    let _ = send_return_key();
                }
                schedule_clipboard_restore(saved, written_seq, config.clone());
                InsertionOutcome::InsertedViaClipboard
            }
            Err(_) => match copy_only(text, config) {
                Ok(_) => InsertionOutcome::FocusChangedCopiedToClipboard,
                Err(err) => InsertionOutcome::Failed(err.to_string()),
            },
        }
    }

    pub(super) fn perform_insert(
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
        allow_focus_change: bool,
        config: &InsertionConfig,
    ) -> InsertionOutcome {
        let live = capture_target_snapshot();

        if let Some(gated) = evaluate_pre_insert_gate(
            snapshot,
            live.window_handle,
            live.is_password_field,
            live.is_elevated,
            allow_focus_change,
        ) {
            return match gated {
                InsertionOutcome::BlockedPasswordField => InsertionOutcome::BlockedPasswordField,
                InsertionOutcome::ElevatedAppCopiedToClipboard => match copy_only(text, config) {
                    Ok(_) => InsertionOutcome::ElevatedAppCopiedToClipboard,
                    Err(e) => InsertionOutcome::Failed(e.to_string()),
                },
                InsertionOutcome::FocusChangedCopiedToClipboard => match copy_only(text, config) {
                    Ok(_) => InsertionOutcome::FocusChangedCopiedToClipboard,
                    Err(e) => InsertionOutcome::Failed(e.to_string()),
                },
                other => other,
            };
        }

        // Wait for physical talk-key modifiers to release before sending synthetic input.
        wait_for_modifiers_released(config);

        // Primary path: snapshot clipboard -> write UTF-16 + exclusion -> Ctrl+V -> safe 1.0s restore.
        let clipboard_prep: Result<(ClipboardSnapshot, u32), YapError> = (|| {
            let saved;
            {
                let _guard = ClipboardGuard::open_with_retry(
                    config.clipboard_open_retries,
                    config.clipboard_retry_delay,
                )?;
                saved = snapshot_open_clipboard();
                write_open_clipboard_text(text, !config.keep_in_clipboard_history)?;
            }
            // SAFETY: Captures sequence immediately after closing clipboard.
            let seq = unsafe { GetClipboardSequenceNumber() };
            Ok((saved, seq))
        })();

        match clipboard_prep {
            Ok((saved, written_seq)) => {
                if let Err(err) = send_ctrl_v() {
                    schedule_clipboard_restore(saved, written_seq, config.clone());
                    return InsertionOutcome::Failed(err.to_string());
                }

                if press_enter {
                    thread::sleep(config.enter_delay);
                    let _ = send_return_key();
                }

                schedule_clipboard_restore(saved, written_seq, config.clone());
                InsertionOutcome::InsertedViaClipboard
            }
            Err(_) => {
                // Fallback when clipboard cannot be opened after retries: direct Unicode SendInput.
                match send_unicode_typing(text) {
                    Ok(()) => {
                        if press_enter {
                            thread::sleep(config.enter_delay);
                            let _ = send_return_key();
                        }
                        InsertionOutcome::InsertedViaUnicodeTyping
                    }
                    Err(err) => InsertionOutcome::Failed(err.to_string()),
                }
            }
        }
    }
}

/// Windows implementation of `yap_core::traits::TextInserter`.
#[derive(Debug, Clone, Default)]
pub struct WindowsTextInserter {
    config: InsertionConfig,
}

impl WindowsTextInserter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_config(config: InsertionConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub fn config(&self) -> &InsertionConfig {
        &self.config
    }

    /// Fast non-UIA target snapshot for hotkey-down (`< 1 ms`, checks `ES_PASSWORD` and UIPI
    /// elevation with ZERO COM initialization). Follow up with `probe_focused_uia_session` off the
    /// coordinator thread to verify UIA `CurrentIsPassword`.
    #[must_use]
    pub fn snapshot_target_fast(&self) -> TargetSnapshot {
        #[cfg(windows)]
        {
            win_impl::capture_target_snapshot_fast()
        }
        #[cfg(not(windows))]
        {
            TargetSnapshot::default()
        }
    }

    /// Copies text to the Windows clipboard (without scheduling a restore) and returns
    /// the resulting clipboard sequence number.
    pub fn copy_to_clipboard_only(&self, text: &str) -> Result<u32, YapError> {
        #[cfg(windows)]
        {
            win_impl::copy_only(text, &self.config)
        }
        #[cfg(not(windows))]
        {
            let _ = text;
            Err(YapError::Unsupported(
                "Windows clipboard insertion is only available on Windows".into(),
            ))
        }
    }

    /// Inserts text with optional opt-in original-field window restoration (OFF by default).
    ///
    /// - When `original_field_enabled == false`, behaves identically to `insert_with_options`.
    /// - When `original_field_enabled == true`, attempts to restore/activate `snapshot.window_handle`
    ///   ONLY if `IsWindow` + non-password + non-elevated, re-checks password & elevation gates
    ///   after activation, pastes once with sticky anti-double-paste semantics, or copies safely
    ///   to the clipboard if restoration fails.
    pub fn insert_with_original_field_option(
        &self,
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
        original_field_enabled: bool,
    ) -> InsertionOutcome {
        if !original_field_enabled {
            return self.insert_with_options(text, snapshot, press_enter);
        }
        #[cfg(windows)]
        {
            win_impl::perform_insert_original_field(text, snapshot, press_enter, &self.config)
        }
        #[cfg(not(windows))]
        {
            let _ = (text, snapshot, press_enter);
            InsertionOutcome::Failed("Windows text insertion is only available on Windows".into())
        }
    }

    /// Inserts text when explicitly voice-routed to a newly focused app (allows focus change
    /// while still enforcing password-field blocking and UIPI admin detection).
    pub fn insert_voice_routed(
        &self,
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
    ) -> InsertionOutcome {
        #[cfg(windows)]
        {
            win_impl::perform_insert(text, snapshot, press_enter, true, &self.config)
        }
        #[cfg(not(windows))]
        {
            let _ = (text, snapshot, press_enter);
            InsertionOutcome::Failed("Windows text insertion is only available on Windows".into())
        }
    }
}

impl TextInserter for WindowsTextInserter {
    fn snapshot_target(&self) -> TargetSnapshot {
        #[cfg(windows)]
        {
            win_impl::capture_target_snapshot()
        }
        #[cfg(not(windows))]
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
        #[cfg(windows)]
        {
            win_impl::perform_insert(text, snapshot, press_enter, false, &self.config)
        }
        #[cfg(not(windows))]
        {
            let _ = (text, snapshot, press_enter);
            InsertionOutcome::Failed("Windows text insertion is only available on Windows".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_bmp_devanagari_and_surrogate_pairs_to_utf16() {
        assert_eq!(encode_utf16_units("Hi"), vec![0x0048, 0x0069]);
        // Rocket emoji U+1F680 encodes to surrogate pair [0xD83D, 0xDE80].
        assert_eq!(encode_utf16_units("🚀"), vec![0xD83D, 0xDE80]);
        // Devanagari "नम" -> [0x0928, 0x092E]
        assert_eq!(encode_utf16_units("नम"), vec![0x0928, 0x092E]);

        let null_term = encode_utf16_null_terminated("A🚀");
        assert_eq!(null_term, vec![0x0041, 0xD83D, 0xDE80, 0x0000]);
    }

    #[test]
    fn builds_unicode_key_events_with_paired_surrogates_and_newlines() {
        let events = build_unicode_key_events("A🚀\r\nB");
        assert_eq!(
            events,
            vec![
                UnicodeKeyAction::CodeUnit {
                    unit: 0x0041,
                    is_key_up: false,
                },
                UnicodeKeyAction::CodeUnit {
                    unit: 0x0041,
                    is_key_up: true,
                },
                UnicodeKeyAction::CodeUnit {
                    unit: 0xD83D,
                    is_key_up: false,
                },
                UnicodeKeyAction::CodeUnit {
                    unit: 0xDE80,
                    is_key_up: false,
                },
                UnicodeKeyAction::CodeUnit {
                    unit: 0xD83D,
                    is_key_up: true,
                },
                UnicodeKeyAction::CodeUnit {
                    unit: 0xDE80,
                    is_key_up: true,
                },
                UnicodeKeyAction::ReturnKey { is_key_up: false },
                UnicodeKeyAction::ReturnKey { is_key_up: true },
                UnicodeKeyAction::CodeUnit {
                    unit: 0x0042,
                    is_key_up: false,
                },
                UnicodeKeyAction::CodeUnit {
                    unit: 0x0042,
                    is_key_up: true,
                },
            ]
        );
    }

    #[test]
    fn clipboard_sequence_guard_only_restores_on_exact_match() {
        assert_eq!(
            should_restore_clipboard(42, 42),
            ClipboardRestoreDecision::Restore
        );
        assert_eq!(
            should_restore_clipboard(42, 43),
            ClipboardRestoreDecision::SkipUserModified
        );
        assert_eq!(
            should_restore_clipboard(42, 41),
            ClipboardRestoreDecision::SkipUserModified
        );
    }

    #[test]
    fn filters_non_hglobal_gdi_clipboard_formats() {
        assert!(is_hglobal_clipboard_format(1)); // CF_TEXT
        assert!(is_hglobal_clipboard_format(13)); // CF_UNICODETEXT
        assert!(is_hglobal_clipboard_format(8)); // CF_DIB
        assert!(is_hglobal_clipboard_format(15)); // CF_HDROP
        assert!(is_hglobal_clipboard_format(0xC012)); // Registered format (HTML/PNG/etc.)

        assert!(!is_hglobal_clipboard_format(0));
        assert!(!is_hglobal_clipboard_format(2)); // CF_BITMAP
        assert!(!is_hglobal_clipboard_format(3)); // CF_METAFILEPICT
        assert!(!is_hglobal_clipboard_format(9)); // CF_PALETTE
        assert!(!is_hglobal_clipboard_format(14)); // CF_ENHMETAFILE
        assert!(!is_hglobal_clipboard_format(0x0080)); // CF_OWNERDISPLAY
        assert!(!is_hglobal_clipboard_format(0x0082)); // CF_DSPBITMAP
    }

    #[test]
    fn pre_insert_gate_prioritizes_password_then_focus_then_elevation() {
        let base = TargetSnapshot {
            window_handle: 100,
            process_id: 42,
            process_name: Some("notepad.exe".into()),
            is_password_field: false,
            is_elevated: false,
        };

        // Password blocks even if focus changed or elevated.
        assert_eq!(
            evaluate_pre_insert_gate(&base, 200, true, true, false),
            Some(InsertionOutcome::BlockedPasswordField)
        );
        let pw_snapshot = TargetSnapshot {
            is_password_field: true,
            ..base.clone()
        };
        assert_eq!(
            evaluate_pre_insert_gate(&pw_snapshot, 100, false, false, false),
            Some(InsertionOutcome::BlockedPasswordField)
        );

        // Focus change redirects to clipboard unless voice-routed.
        assert_eq!(
            evaluate_pre_insert_gate(&base, 200, false, false, false),
            Some(InsertionOutcome::FocusChangedCopiedToClipboard)
        );
        assert_eq!(
            evaluate_pre_insert_gate(&base, 200, false, false, true),
            None
        );

        // Elevated target redirects to clipboard.
        assert_eq!(
            evaluate_pre_insert_gate(&base, 100, false, true, false),
            Some(InsertionOutcome::ElevatedAppCopiedToClipboard)
        );

        // Normal same-window non-password non-elevated target passes.
        assert_eq!(
            evaluate_pre_insert_gate(&base, 100, false, false, false),
            None
        );
    }

    #[test]
    fn clipboard_snapshot_debug_redacts_payload() {
        let snapshot = ClipboardSnapshot {
            entries: vec![(13, b"TOP_SECRET_CLIPBOARD_DATA".to_vec())],
        };
        let debug = format!("{snapshot:?}");
        assert!(!debug.contains("TOP_SECRET"));
        assert!(debug.contains("format_count: 1"));
    }

    #[test]
    fn utf16_encoding_handles_empty_and_mixed_hinglish_emoji() {
        assert!(encode_utf16_units("").is_empty());
        assert_eq!(encode_utf16_null_terminated(""), vec![0x0000]);

        let units = encode_utf16_units("Yaar 🎉");
        // "Yaar " (5 BMP units) + U+1F389 (surrogate pair [0xD83C, 0xDF89]) = 7 UTF-16 code units.
        assert_eq!(units.len(), 7);
        assert_eq!(&units[5..], &[0xD83C, 0xDF89]);
    }

    #[test]
    fn inserter_blocks_password_snapshot_immediately() {
        let inserter = WindowsTextInserter::new();
        let pw_target = TargetSnapshot {
            window_handle: 0,
            process_id: 0,
            process_name: Some("chrome.exe".into()),
            is_password_field: true,
            is_elevated: false,
        };
        assert_eq!(
            inserter.insert("sensitive text", &pw_target),
            InsertionOutcome::BlockedPasswordField
        );
    }

    #[test]
    fn snapshot_target_executes_without_panicking() {
        let inserter = WindowsTextInserter::new();
        let _snapshot = inserter.snapshot_target();
    }

    #[test]
    fn insert_with_original_field_option_blocks_password_snapshot() {
        let inserter = WindowsTextInserter::new();
        let pw_target = TargetSnapshot {
            window_handle: 1234,
            process_id: 42,
            process_name: Some("chrome.exe".into()),
            is_password_field: true,
            is_elevated: false,
        };
        assert_eq!(
            inserter.insert_with_original_field_option("secret", &pw_target, false, true),
            InsertionOutcome::BlockedPasswordField
        );
        assert_eq!(
            inserter.insert_with_original_field_option("secret", &pw_target, false, false),
            InsertionOutcome::BlockedPasswordField
        );
    }

    #[test]
    fn should_attempt_original_window_restore_enforces_safety_gates() {
        let base = TargetSnapshot {
            window_handle: 100,
            process_id: 42,
            process_name: Some("notepad.exe".into()),
            is_password_field: false,
            is_elevated: false,
        };
        // Off by default -> never restore.
        assert!(!should_attempt_original_window_restore(&base, 200, false));
        // Enabled and focus changed on safe target -> attempt restore.
        assert!(should_attempt_original_window_restore(&base, 200, true));
        // Already focused on same window -> no restore needed.
        assert!(!should_attempt_original_window_restore(&base, 100, true));
        // Password / elevated / zero HWND -> never restore.
        assert!(!should_attempt_original_window_restore(
            &TargetSnapshot {
                is_password_field: true,
                ..base.clone()
            },
            200,
            true
        ));
        assert!(!should_attempt_original_window_restore(
            &TargetSnapshot {
                is_elevated: true,
                ..base.clone()
            },
            200,
            true
        ));
        assert!(!should_attempt_original_window_restore(
            &TargetSnapshot {
                window_handle: 0,
                ..base
            },
            200,
            true
        ));
    }
}
