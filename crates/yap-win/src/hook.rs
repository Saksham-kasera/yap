//! Low-level Win32 keyboard hook (`WH_KEYBOARD_LL`) on a dedicated message-pump thread.
//!
//! Callback invariant: `LowLevelKeyboardProc` does zero heap allocations, zero blocking
//! locks, and zero I/O—it forwards a tiny `Copy` `KeyHookEvent` via `try_send` and
//! immediately calls `CallNextHookEx`.

use std::sync::mpsc::Receiver;

use yap_core::traits::YapError;

// Win32 Virtual-Key constants (platform-independent values so pure unit tests always work).
const VK_SHIFT_CODE: u32 = 0x10;
const VK_CONTROL_CODE: u32 = 0x11;
const VK_MENU_CODE: u32 = 0x12;
const VK_ESCAPE_CODE: u32 = 0x1B;
const VK_LWIN_CODE: u32 = 0x5B;
const VK_RWIN_CODE: u32 = 0x5C;
const VK_LSHIFT_CODE: u32 = 0xA0;
const VK_RSHIFT_CODE: u32 = 0xA1;
const VK_LCONTROL_CODE: u32 = 0xA2;
const VK_RCONTROL_CODE: u32 = 0xA3;
const VK_LMENU_CODE: u32 = 0xA4;
const VK_RMENU_CODE: u32 = 0xA5;

/// Standard PS/2 / Windows hardware scan code for Right Shift.
const SCAN_CODE_RSHIFT: u32 = 0x36;

/// `KBDLLHOOKSTRUCT::flags` bit for injected events (`LLKHF_INJECTED`).
const LLKHF_INJECTED_FLAG: u32 = 0x10;
/// `KBDLLHOOKSTRUCT::flags` bit for extended keys (`LLKHF_EXTENDED`).
#[cfg(windows)]
const LLKHF_EXTENDED_FLAG: u32 = 0x01;

const WM_KEYDOWN_MSG: usize = 0x0100;
const WM_KEYUP_MSG: usize = 0x0101;
const WM_SYSKEYDOWN_MSG: usize = 0x0104;
const WM_SYSKEYUP_MSG: usize = 0x0105;

/// Left/right distinction for modifier keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModifierSide {
    Left,
    Right,
}

/// Side-specific modifier keys distinguished by Yap's shortcut engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModifierKey {
    Control(ModifierSide),
    Alt(ModifierSide),
    Shift(ModifierSide),
    Win(ModifierSide),
}

/// Semantic key classification produced from a Win32 virtual key + scan code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MappedKey {
    Modifier(ModifierKey),
    Escape,
    Other(u32),
}

/// Minimal `Copy` key event forwarded out of `LowLevelKeyboardProc` over a bounded channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyHookEvent {
    pub vk_code: u32,
    pub scan_code: u32,
    pub is_down: bool,
    pub is_extended: bool,
    pub timestamp_ms: u32,
    pub key: MappedKey,
}

/// Maps a Win32 virtual-key code, scan code, and extended-key flag to a `MappedKey`.
#[must_use]
pub fn map_virtual_key(vk_code: u32, scan_code: u32, is_extended: bool) -> MappedKey {
    match vk_code {
        VK_RCONTROL_CODE => MappedKey::Modifier(ModifierKey::Control(ModifierSide::Right)),
        VK_LCONTROL_CODE => MappedKey::Modifier(ModifierKey::Control(ModifierSide::Left)),
        VK_CONTROL_CODE => {
            let side = if is_extended {
                ModifierSide::Right
            } else {
                ModifierSide::Left
            };
            MappedKey::Modifier(ModifierKey::Control(side))
        }
        VK_RMENU_CODE => MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Right)),
        VK_LMENU_CODE => MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Left)),
        VK_MENU_CODE => {
            let side = if is_extended {
                ModifierSide::Right
            } else {
                ModifierSide::Left
            };
            MappedKey::Modifier(ModifierKey::Alt(side))
        }
        VK_RSHIFT_CODE => MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Right)),
        VK_LSHIFT_CODE => MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Left)),
        VK_SHIFT_CODE => {
            let side = if scan_code == SCAN_CODE_RSHIFT {
                ModifierSide::Right
            } else {
                ModifierSide::Left
            };
            MappedKey::Modifier(ModifierKey::Shift(side))
        }
        VK_RWIN_CODE => MappedKey::Modifier(ModifierKey::Win(ModifierSide::Right)),
        VK_LWIN_CODE => MappedKey::Modifier(ModifierKey::Win(ModifierSide::Left)),
        VK_ESCAPE_CODE => MappedKey::Escape,
        other => MappedKey::Other(other),
    }
}

/// Returns `true` when the `KBDLLHOOKSTRUCT::flags` bitmask indicates an injected event
/// (`LLKHF_INJECTED` = `0x10`), such as Yap's own `SendInput` `Ctrl+V`.
#[must_use]
pub fn is_injected_event(flags: u32) -> bool {
    (flags & LLKHF_INJECTED_FLAG) != 0
}

/// Classifies a Win32 keyboard hook message (`WM_KEYDOWN`/`WM_SYSKEYDOWN` -> `Some(true)`,
/// `WM_KEYUP`/`WM_SYSKEYUP` -> `Some(false)`).
#[must_use]
pub fn classify_key_message(wparam: usize) -> Option<bool> {
    match wparam {
        WM_KEYDOWN_MSG | WM_SYSKEYDOWN_MSG => Some(true),
        WM_KEYUP_MSG | WM_SYSKEYUP_MSG => Some(false),
        _ => None,
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::mpsc::{sync_channel, SyncSender};
    use std::sync::Mutex;
    use std::thread::{self, JoinHandle};
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
        HC_ACTION, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_QUIT,
    };

    /// Global slot holding the active hook's bounded channel sender.
    ///
    /// Accessed via `try_lock()` inside `LowLevelKeyboardProc` so the hook callback
    /// NEVER blocks Windows input even during shutdown.
    static HOOK_SENDER: Mutex<Option<SyncSender<KeyHookEvent>>> = Mutex::new(None);

    unsafe extern "system" fn low_level_keyboard_proc(
        n_code: i32,
        w_param: WPARAM,
        l_param: LPARAM,
    ) -> LRESULT {
        if n_code == HC_ACTION as i32 && l_param.0 != 0 {
            // SAFETY: For `WH_KEYBOARD_LL` with `n_code == HC_ACTION`, `l_param` points to a
            // valid `KBDLLHOOKSTRUCT` for the duration of this callback.
            let info = unsafe { &*(l_param.0 as *const KBDLLHOOKSTRUCT) };
            let flags = info.flags.0;

            if !is_injected_event(flags) {
                if let Some(is_down) = classify_key_message(w_param.0) {
                    let is_extended = (flags & LLKHF_EXTENDED_FLAG) != 0;
                    let event = KeyHookEvent {
                        vk_code: info.vkCode,
                        scan_code: info.scanCode,
                        is_down,
                        is_extended,
                        timestamp_ms: info.time,
                        key: map_virtual_key(info.vkCode, info.scanCode, is_extended),
                    };

                    if let Ok(guard) = HOOK_SENDER.try_lock() {
                        if let Some(tx) = guard.as_ref() {
                            // Non-blocking send: drops cleanly if consumer falls behind.
                            let _ = tx.try_send(event);
                        }
                    }
                }
            }
        }

        // SAFETY: Forwarding to the next hook in the chain is always required.
        unsafe { CallNextHookEx(None, n_code, w_param, l_param) }
    }

    pub(super) struct WinHookInner {
        thread_id: u32,
        join_handle: Option<JoinHandle<()>>,
    }

    impl WinHookInner {
        pub(super) fn start(
            channel_capacity: usize,
        ) -> Result<(Self, Receiver<KeyHookEvent>), YapError> {
            let capacity = channel_capacity.max(1);
            let (event_tx, event_rx) = sync_channel::<KeyHookEvent>(capacity);
            let (ready_tx, ready_rx) = sync_channel::<Result<u32, String>>(1);

            {
                let mut slot = HOOK_SENDER.lock().map_err(|_| {
                    YapError::HookError("keyboard hook sender mutex poisoned".into())
                })?;
                if slot.is_some() {
                    return Err(YapError::HookError(
                        "a keyboard hook instance is already active".into(),
                    ));
                }
                *slot = Some(event_tx);
            }

            let join_handle = thread::Builder::new()
                .name("yap-keyboard-hook".into())
                .spawn(move || {
                    // SAFETY: Returns the OS thread ID of this dedicated message-pump thread.
                    let thread_id = unsafe { GetCurrentThreadId() };

                    // SAFETY: `low_level_keyboard_proc` is a valid `HOOKPROC` for `WH_KEYBOARD_LL`.
                    let hook = unsafe {
                        SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), None, 0)
                    };

                    let hhook = match hook {
                        Ok(h) => {
                            let _ = ready_tx.send(Ok(thread_id));
                            h
                        }
                        Err(err) => {
                            let _ = ready_tx.send(Err(format!(
                                "SetWindowsHookExW failed (HRESULT 0x{:08X})",
                                err.code().0 as u32
                            )));
                            return;
                        }
                    };

                    let mut msg = MSG::default();
                    // SAFETY: Standard Win32 thread message pump; exits when `WM_QUIT` arrives (0)
                    // or on error (-1).
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {}

                    // SAFETY: `hhook` was installed by this thread and has not been unhooked yet.
                    let _ = unsafe { UnhookWindowsHookEx(hhook) };
                })
                .map_err(|err| {
                    clear_sender_slot();
                    YapError::HookError(format!("failed to spawn hook thread: {err}"))
                })?;

            match ready_rx.recv() {
                Ok(Ok(thread_id)) => Ok((
                    Self {
                        thread_id,
                        join_handle: Some(join_handle),
                    },
                    event_rx,
                )),
                Ok(Err(msg)) => {
                    clear_sender_slot();
                    let _ = join_handle.join();
                    Err(YapError::HookError(msg))
                }
                Err(_) => {
                    clear_sender_slot();
                    let _ = join_handle.join();
                    Err(YapError::HookError(
                        "keyboard hook thread exited before initialization completed".into(),
                    ))
                }
            }
        }
    }

    impl Drop for WinHookInner {
        fn drop(&mut self) {
            clear_sender_slot();
            if self.thread_id != 0 {
                // SAFETY: Posting `WM_QUIT` cleanly exits `GetMessageW` on the hook thread.
                let _ =
                    unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            }
            if let Some(handle) = self.join_handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn clear_sender_slot() {
        if let Ok(mut slot) = HOOK_SENDER.lock() {
            *slot = None;
        }
    }
}

/// Active `WH_KEYBOARD_LL` keyboard hook handle.
///
/// Uninstalls the hook and terminates the message-pump thread cleanly on `Drop`.
pub struct KeyboardHook {
    #[cfg(windows)]
    _inner: win_impl::WinHookInner,
    #[cfg(not(windows))]
    _private: (),
}

impl KeyboardHook {
    /// Starts the low-level keyboard hook with a default bounded channel capacity (256).
    pub fn start_default() -> Result<(Self, Receiver<KeyHookEvent>), YapError> {
        Self::start(256)
    }

    /// Starts the low-level keyboard hook on a dedicated thread with a bounded channel.
    pub fn start(channel_capacity: usize) -> Result<(Self, Receiver<KeyHookEvent>), YapError> {
        #[cfg(windows)]
        {
            let (inner, rx) = win_impl::WinHookInner::start(channel_capacity)?;
            Ok((Self { _inner: inner }, rx))
        }
        #[cfg(not(windows))]
        {
            let _ = channel_capacity;
            Err(YapError::Unsupported(
                "WH_KEYBOARD_LL hook is only available on Windows".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_right_and_left_modifiers_distinctly() {
        assert_eq!(
            map_virtual_key(0xA3, 0x1D, true),
            MappedKey::Modifier(ModifierKey::Control(ModifierSide::Right))
        );
        assert_eq!(
            map_virtual_key(0xA2, 0x1D, false),
            MappedKey::Modifier(ModifierKey::Control(ModifierSide::Left))
        );
        assert_eq!(
            map_virtual_key(0xA5, 0x38, true),
            MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Right))
        );
        assert_eq!(
            map_virtual_key(0xA4, 0x38, false),
            MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Left))
        );
        assert_eq!(
            map_virtual_key(0xA1, 0x36, false),
            MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Right))
        );
        assert_eq!(
            map_virtual_key(0xA0, 0x2A, false),
            MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Left))
        );
        assert_eq!(
            map_virtual_key(0x5C, 0x5C, true),
            MappedKey::Modifier(ModifierKey::Win(ModifierSide::Right))
        );
        assert_eq!(
            map_virtual_key(0x5B, 0x5B, true),
            MappedKey::Modifier(ModifierKey::Win(ModifierSide::Left))
        );
        assert_eq!(map_virtual_key(0x1B, 0x01, false), MappedKey::Escape);
        assert_eq!(map_virtual_key(0x41, 0x1E, false), MappedKey::Other(0x41));
    }

    #[test]
    fn maps_generic_modifier_vks_using_extended_and_scan_code() {
        assert_eq!(
            map_virtual_key(0x11, 0x1D, true),
            MappedKey::Modifier(ModifierKey::Control(ModifierSide::Right))
        );
        assert_eq!(
            map_virtual_key(0x11, 0x1D, false),
            MappedKey::Modifier(ModifierKey::Control(ModifierSide::Left))
        );
        assert_eq!(
            map_virtual_key(0x12, 0x38, true),
            MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Right))
        );
        assert_eq!(
            map_virtual_key(0x12, 0x38, false),
            MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Left))
        );
        assert_eq!(
            map_virtual_key(0x10, 0x36, false),
            MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Right))
        );
        assert_eq!(
            map_virtual_key(0x10, 0x2A, false),
            MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Left))
        );
    }

    #[test]
    fn detects_injected_llkhf_flag() {
        assert!(is_injected_event(0x10));
        assert!(is_injected_event(0x11));
        assert!(!is_injected_event(0x00));
        assert!(!is_injected_event(0x01));
    }

    #[test]
    fn classifies_keydown_syskeydown_keyup_syskeyup() {
        assert_eq!(classify_key_message(0x0100), Some(true)); // WM_KEYDOWN
        assert_eq!(classify_key_message(0x0104), Some(true)); // WM_SYSKEYDOWN
        assert_eq!(classify_key_message(0x0101), Some(false)); // WM_KEYUP
        assert_eq!(classify_key_message(0x0105), Some(false)); // WM_SYSKEYUP
        assert_eq!(classify_key_message(0x0000), None);
    }

    #[test]
    fn bounded_channel_drops_when_full_without_blocking() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<KeyHookEvent>(2);
        let ev = KeyHookEvent {
            vk_code: VK_RCONTROL_CODE,
            scan_code: 0x1D,
            is_down: true,
            is_extended: true,
            timestamp_ms: 100,
            key: map_virtual_key(VK_RCONTROL_CODE, 0x1D, true),
        };
        assert!(tx.try_send(ev).is_ok());
        assert!(tx.try_send(ev).is_ok());
        assert!(tx.try_send(ev).is_err());
        assert_eq!(rx.try_recv().ok(), Some(ev));
    }

    #[test]
    fn keyboard_hook_starts_stops_and_restarts_cleanly() {
        let (hook1, _rx1) = KeyboardHook::start_default().expect("first hook should start cleanly");
        drop(hook1);

        let (hook2, _rx2) =
            KeyboardHook::start_default().expect("second hook should start cleanly after drop");
        drop(hook2);
    }
}
