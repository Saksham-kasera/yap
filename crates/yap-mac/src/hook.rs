//! Global macOS keyboard hook (`CGEventTap`) on a dedicated `CFRunLoop` thread.
//!
//! Translates macOS `CGKeyCode` values directly into Yap's canonical virtual-key space
//! so `yap-core`'s shortcut state machine runs identically on Windows and macOS.

use std::sync::mpsc::Receiver;

use yap_core::shortcut::{
    VK_CAPITAL, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F13, VK_F2, VK_F3, VK_F4, VK_F5,
    VK_F6, VK_F7, VK_F8, VK_F9, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_OEM_3, VK_RCONTROL,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SPACE,
};
use yap_core::traits::YapError;

// macOS hardware virtual key codes (HIToolbox/Events.h).
const KVK_ESCAPE: u16 = 0x35;
const KVK_SPACE: u16 = 0x31;
const KVK_CAPS_LOCK: u16 = 0x39;
const KVK_GRAVE: u16 = 0x32;
const KVK_LEFT_COMMAND: u16 = 0x37;
const KVK_RIGHT_COMMAND: u16 = 0x36;
const KVK_LEFT_OPTION: u16 = 0x3A;
const KVK_RIGHT_OPTION: u16 = 0x3D;
const KVK_LEFT_SHIFT: u16 = 0x38;
const KVK_RIGHT_SHIFT: u16 = 0x3C;
const KVK_LEFT_CONTROL: u16 = 0x3B;
const KVK_RIGHT_CONTROL: u16 = 0x3E;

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

/// Semantic key classification matching `yap-win::hook::MappedKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MappedKey {
    Modifier(ModifierKey),
    Escape,
    Other(u32),
}

/// Minimal `Copy` key event forwarded out of the `CGEventTap` callback over a bounded channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyHookEvent {
    pub vk_code: u32,
    pub scan_code: u32,
    pub is_down: bool,
    pub is_extended: bool,
    pub timestamp_ms: u32,
    pub key: MappedKey,
}

/// Translates a macOS `CGKeyCode` into Yap's canonical `(vk_code, MappedKey)` pair.
#[must_use]
pub fn map_mac_keycode(keycode: u16) -> (u32, MappedKey) {
    match keycode {
        KVK_RIGHT_CONTROL => (
            u32::from(VK_RCONTROL),
            MappedKey::Modifier(ModifierKey::Control(ModifierSide::Right)),
        ),
        KVK_LEFT_CONTROL => (
            u32::from(VK_LCONTROL),
            MappedKey::Modifier(ModifierKey::Control(ModifierSide::Left)),
        ),
        KVK_RIGHT_OPTION => (
            u32::from(VK_RMENU),
            MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Right)),
        ),
        KVK_LEFT_OPTION => (
            u32::from(VK_LMENU),
            MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Left)),
        ),
        KVK_RIGHT_SHIFT => (
            u32::from(VK_RSHIFT),
            MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Right)),
        ),
        KVK_LEFT_SHIFT => (
            u32::from(VK_LSHIFT),
            MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Left)),
        ),
        KVK_RIGHT_COMMAND => (
            u32::from(VK_RWIN),
            MappedKey::Modifier(ModifierKey::Win(ModifierSide::Right)),
        ),
        KVK_LEFT_COMMAND => (
            u32::from(VK_LWIN),
            MappedKey::Modifier(ModifierKey::Win(ModifierSide::Left)),
        ),
        KVK_ESCAPE => (u32::from(VK_ESCAPE), MappedKey::Escape),
        KVK_SPACE => (u32::from(VK_SPACE), MappedKey::Other(u32::from(VK_SPACE))),
        KVK_CAPS_LOCK => (
            u32::from(VK_CAPITAL),
            MappedKey::Other(u32::from(VK_CAPITAL)),
        ),
        KVK_GRAVE => (u32::from(VK_OEM_3), MappedKey::Other(u32::from(VK_OEM_3))),
        // Function keys
        0x7A => (u32::from(VK_F1), MappedKey::Other(u32::from(VK_F1))),
        0x78 => (u32::from(VK_F2), MappedKey::Other(u32::from(VK_F2))),
        0x63 => (u32::from(VK_F3), MappedKey::Other(u32::from(VK_F3))),
        0x76 => (u32::from(VK_F4), MappedKey::Other(u32::from(VK_F4))),
        0x60 => (u32::from(VK_F5), MappedKey::Other(u32::from(VK_F5))),
        0x61 => (u32::from(VK_F6), MappedKey::Other(u32::from(VK_F6))),
        0x62 => (u32::from(VK_F7), MappedKey::Other(u32::from(VK_F7))),
        0x64 => (u32::from(VK_F8), MappedKey::Other(u32::from(VK_F8))),
        0x65 => (u32::from(VK_F9), MappedKey::Other(u32::from(VK_F9))),
        0x6D => (u32::from(VK_F10), MappedKey::Other(u32::from(VK_F10))),
        0x67 => (u32::from(VK_F11), MappedKey::Other(u32::from(VK_F11))),
        0x6F => (u32::from(VK_F12), MappedKey::Other(u32::from(VK_F12))),
        0x69 => (u32::from(VK_F13), MappedKey::Other(u32::from(VK_F13))),
        // Digits 0..9 and letters A..Z mapped to ASCII VK codes
        other => {
            let vk = map_ansi_alphanumeric(other).unwrap_or_else(|| u32::from(other) | 0x1000);
            (vk, MappedKey::Other(vk))
        }
    }
}

fn map_ansi_alphanumeric(keycode: u16) -> Option<u32> {
    let ch = match keycode {
        0x00 => b'A',
        0x0B => b'B',
        0x08 => b'C',
        0x02 => b'D',
        0x0E => b'E',
        0x03 => b'F',
        0x05 => b'G',
        0x04 => b'H',
        0x22 => b'I',
        0x26 => b'J',
        0x28 => b'K',
        0x25 => b'L',
        0x2E => b'M',
        0x2D => b'N',
        0x1F => b'O',
        0x23 => b'P',
        0x0C => b'Q',
        0x0F => b'R',
        0x01 => b'S',
        0x11 => b'T',
        0x20 => b'U',
        0x09 => b'V',
        0x0D => b'W',
        0x07 => b'X',
        0x10 => b'Y',
        0x06 => b'Z',
        0x1D => b'0',
        0x12 => b'1',
        0x13 => b'2',
        0x14 => b'3',
        0x15 => b'4',
        0x17 => b'5',
        0x16 => b'6',
        0x1A => b'7',
        0x1C => b'8',
        0x19 => b'9',
        _ => return None,
    };
    Some(u32::from(ch))
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use super::*;
    use std::ffi::c_void;
    use std::sync::mpsc::{sync_channel, SyncSender};

    type YapMacKeyCallback =
        extern "C" fn(keycode: u16, is_down: bool, timestamp_ms: u32, user_data: *mut c_void);

    extern "C" {
        fn yap_mac_hook_start(callback: YapMacKeyCallback, user_data: *mut c_void) -> *mut c_void;
        fn yap_mac_hook_stop(handle: *mut c_void);
    }

    extern "C" fn on_key_event(
        keycode: u16,
        is_down: bool,
        timestamp_ms: u32,
        user_data: *mut c_void,
    ) {
        if user_data.is_null() {
            return;
        }
        // SAFETY: `user_data` points to a heap-allocated `SyncSender<KeyHookEvent>` kept alive
        // until after `yap_mac_hook_stop` joins the event-tap thread.
        let sender = unsafe { &*(user_data.cast::<SyncSender<KeyHookEvent>>()) };
        let (vk_code, key) = map_mac_keycode(keycode);
        let _ = sender.try_send(KeyHookEvent {
            vk_code,
            scan_code: u32::from(keycode),
            is_down,
            is_extended: matches!(
                keycode,
                KVK_RIGHT_CONTROL | KVK_RIGHT_OPTION | KVK_RIGHT_SHIFT | KVK_RIGHT_COMMAND
            ),
            timestamp_ms,
            key,
        });
    }

    pub struct MacHookHandle {
        bridge_handle: *mut c_void,
        sender_ptr: *mut SyncSender<KeyHookEvent>,
    }

    // SAFETY: `yap_mac_hook_stop` stops the CFRunLoop and joins the hook thread before freeing.
    unsafe impl Send for MacHookHandle {}

    impl MacHookHandle {
        pub fn start(capacity: usize) -> Result<(Self, Receiver<KeyHookEvent>), YapError> {
            let (tx, rx) = sync_channel(capacity.max(16));
            let sender_ptr = Box::into_raw(Box::new(tx));
            // SAFETY: `sender_ptr` remains valid until after `yap_mac_hook_stop` returns.
            let bridge_handle = unsafe { yap_mac_hook_start(on_key_event, sender_ptr.cast()) };
            if bridge_handle.is_null() {
                // SAFETY: Hook thread failed to start and will never dereference `sender_ptr`.
                unsafe {
                    drop(Box::from_raw(sender_ptr));
                }
                return Err(YapError::HookError(
                    "macOS Input Monitoring permission is required for global hotkeys. Enable Yap in System Settings -> Privacy & Security -> Input Monitoring.".into(),
                ));
            }
            Ok((
                Self {
                    bridge_handle,
                    sender_ptr,
                },
                rx,
            ))
        }
    }

    impl Drop for MacHookHandle {
        fn drop(&mut self) {
            if !self.bridge_handle.is_null() {
                // SAFETY: Joins the tap thread so `on_key_event` can never run again.
                unsafe {
                    yap_mac_hook_stop(self.bridge_handle);
                }
                self.bridge_handle = std::ptr::null_mut();
            }
            if !self.sender_ptr.is_null() {
                // SAFETY: Exclusive owner after tap thread joined.
                unsafe {
                    drop(Box::from_raw(self.sender_ptr));
                }
                self.sender_ptr = std::ptr::null_mut();
            }
        }
    }
}

/// Owned handle to Yap's global macOS keyboard hook (`CGEventTap`).
pub struct KeyboardHook {
    #[cfg(target_os = "macos")]
    _inner: mac_impl::MacHookHandle,
}

impl KeyboardHook {
    /// Starts the global `CGEventTap` listener with a bounded 256-event channel.
    pub fn start_default() -> Result<(Self, Receiver<KeyHookEvent>), YapError> {
        Self::start(256)
    }

    /// Starts the global `CGEventTap` listener with the specified channel capacity.
    pub fn start(channel_capacity: usize) -> Result<(Self, Receiver<KeyHookEvent>), YapError> {
        #[cfg(target_os = "macos")]
        {
            let (inner, rx) = mac_impl::MacHookHandle::start(channel_capacity)?;
            Ok((Self { _inner: inner }, rx))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = channel_capacity;
            Err(YapError::Unsupported(
                "macOS CGEventTap hook is only available on macOS".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_macos_modifiers_function_keys_and_alphanumerics() {
        assert_eq!(
            map_mac_keycode(KVK_RIGHT_OPTION),
            (
                u32::from(VK_RMENU),
                MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Right))
            )
        );
        assert_eq!(
            map_mac_keycode(KVK_LEFT_COMMAND),
            (
                u32::from(VK_LWIN),
                MappedKey::Modifier(ModifierKey::Win(ModifierSide::Left))
            )
        );
        assert_eq!(
            map_mac_keycode(KVK_RIGHT_COMMAND),
            (
                u32::from(VK_RWIN),
                MappedKey::Modifier(ModifierKey::Win(ModifierSide::Right))
            )
        );
        assert_eq!(
            map_mac_keycode(KVK_RIGHT_CONTROL),
            (
                u32::from(VK_RCONTROL),
                MappedKey::Modifier(ModifierKey::Control(ModifierSide::Right))
            )
        );
        assert_eq!(
            map_mac_keycode(KVK_RIGHT_SHIFT),
            (
                u32::from(VK_RSHIFT),
                MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Right))
            )
        );
        assert_eq!(
            map_mac_keycode(KVK_ESCAPE),
            (u32::from(VK_ESCAPE), MappedKey::Escape)
        );
        assert_eq!(
            map_mac_keycode(KVK_SPACE),
            (u32::from(VK_SPACE), MappedKey::Other(u32::from(VK_SPACE)))
        );
        assert_eq!(
            map_mac_keycode(0x60),
            (u32::from(VK_F5), MappedKey::Other(u32::from(VK_F5)))
        );
        assert_eq!(
            map_mac_keycode(0x00),
            (u32::from(b'A'), MappedKey::Other(u32::from(b'A')))
        );
        assert_eq!(
            map_mac_keycode(0x06),
            (u32::from(b'Z'), MappedKey::Other(u32::from(b'Z')))
        );
        assert_eq!(
            map_mac_keycode(0x12),
            (u32::from(b'1'), MappedKey::Other(u32::from(b'1')))
        );
    }
}
