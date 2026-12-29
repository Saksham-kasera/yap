//! Cross-platform OS facade selecting `yap-win` (Windows/other) or `yap-mac` (macOS).
//!
//! Keeps `main.rs`, `pipeline.rs`, and `commands.rs` platform-clean while preserving
//! 100% native behavior on both Windows and macOS.

use serde::{Deserialize, Serialize};

/// Unified permission status payload exposed over Tauri IPC on macOS (`None` on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacPermissionsStatus {
    pub accessibility: bool,
    pub input_monitoring: bool,
    pub microphone: &'static str,
}

#[cfg(target_os = "macos")]
pub use yap_mac::{
    activate_window_for_routing, clear_launchable_apps_cache, enable_per_monitor_dpi_awareness,
    launch_app_and_wait_for_window, launch_target_path_or_uri, list_launchable_apps,
    list_running_route_apps, open_google_search, probe_focused_uia_session,
    read_clipboard_unicode_text, resolve_safe_user_file_or_folder, send_undo_shortcut,
    trim_process_memory, KeyHookEvent, KeyboardHook, MacSecretStore as PlatformSecretStore,
    MacTextInserter as PlatformTextInserter, MappedKey, ModifierKey, ModifierSide, NotchOverlay,
    NotchOverlayHandle, PowerEvent, PowerMonitor, UiaSessionProbe,
};

#[cfg(not(target_os = "macos"))]
pub use yap_win::{
    activate_window_for_routing, clear_launchable_apps_cache, enable_per_monitor_dpi_awareness,
    launch_app_and_wait_for_window, launch_target_path_or_uri, list_launchable_apps,
    list_running_route_apps, open_google_search, probe_focused_uia_session,
    resolve_safe_user_file_or_folder, trim_process_memory, KeyHookEvent, KeyboardHook, MappedKey,
    ModifierKey, ModifierSide, NotchOverlay, NotchOverlayHandle, PowerEvent, PowerMonitor,
    UiaSessionProbe, WindowsSecretStore as PlatformSecretStore,
    WindowsTextInserter as PlatformTextInserter,
};

/// Canonical platform slug sent to the Svelte UI.
#[must_use]
pub const fn platform_id() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "other"
    }
}

/// Human-readable name of the OS-native secret vault.
#[must_use]
pub const fn secret_store_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS Keychain"
    } else {
        "Windows Credential Manager"
    }
}

/// Reads macOS Accessibility / Input Monitoring / Microphone status (`None` on Windows).
#[must_use]
pub fn check_mac_permissions() -> Option<MacPermissionsStatus> {
    #[cfg(target_os = "macos")]
    {
        let status = yap_mac::check_mac_permissions();
        Some(MacPermissionsStatus {
            accessibility: status.accessibility,
            input_monitoring: status.input_monitoring,
            microphone: status.microphone,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Opens an allowlisted macOS System Settings privacy pane.
pub fn open_mac_permission_settings(pane: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        yap_mac::open_mac_permission_settings(pane)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pane;
        Err("macOS System Settings are only available on macOS".to_owned())
    }
}

/// Sends the OS undo chord (`Ctrl+Z` on Windows, `Cmd+Z` on macOS).
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn send_undo_shortcut() -> bool {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Copy, Clone)]
        struct KeybdInput {
            w_vk: u16,
            w_scan: u16,
            dw_flags: u32,
            time: u32,
            dw_extra_info: usize,
        }

        #[repr(C)]
        #[derive(Copy, Clone)]
        union InputUnion {
            ki: KeybdInput,
            _pad: [u8; 32],
        }

        #[repr(C)]
        #[derive(Copy, Clone)]
        struct Input {
            r#type: u32,
            u: InputUnion,
        }

        #[link(name = "user32")]
        extern "system" {
            fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
        }

        const INPUT_KEYBOARD: u32 = 1;
        const KEYEVENTF_KEYUP: u32 = 0x0002;
        const VK_CONTROL: u16 = 0x11;
        const VK_Z: u16 = 0x5A;

        let make_key = |vk: u16, flags: u32| Input {
            r#type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: vk,
                    w_scan: 0,
                    dw_flags: flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };

        let inputs = [
            make_key(VK_CONTROL, 0),
            make_key(VK_Z, 0),
            make_key(VK_Z, KEYEVENTF_KEYUP),
            make_key(VK_CONTROL, KEYEVENTF_KEYUP),
        ];

        // SAFETY: Valid 4-element Win32 INPUT array with matching `cb_size`.
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<Input>() as i32,
            )
        };
        sent == inputs.len() as u32
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Reads plain Unicode text from the OS clipboard without modifying or logging its contents.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn read_clipboard_unicode_text() -> Option<String> {
    #[cfg(windows)]
    {
        use std::time::Duration;

        #[link(name = "user32")]
        extern "system" {
            fn OpenClipboard(hwnd_new_owner: isize) -> i32;
            fn CloseClipboard() -> i32;
            fn GetClipboardData(u_format: u32) -> isize;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalLock(h_mem: isize) -> *const u16;
            fn GlobalUnlock(h_mem: isize) -> i32;
            fn GlobalSize(h_mem: isize) -> usize;
        }

        const CF_UNICODETEXT: u32 = 13;

        let mut opened = false;
        for _ in 0..5 {
            // SAFETY: Standard Win32 clipboard lock for read-only inspection.
            if unsafe { OpenClipboard(0) } != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        if !opened {
            return None;
        }

        let result = (|| {
            // SAFETY: Clipboard is currently open.
            let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
            if handle == 0 {
                return None;
            }
            // SAFETY: `handle` is a valid HGLOBAL owned by the clipboard while open.
            let byte_size = unsafe { GlobalSize(handle) };
            if byte_size < 2 {
                return None;
            }
            let ptr = unsafe { GlobalLock(handle) };
            if ptr.is_null() {
                return None;
            }
            let max_units = byte_size / 2;
            // SAFETY: Locked HGLOBAL contains at most `max_units` UTF-16 code units.
            let slice = unsafe { std::slice::from_raw_parts(ptr, max_units) };
            let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let decoded = String::from_utf16_lossy(&slice[..len]);
            // SAFETY: Matches `GlobalLock`.
            unsafe {
                let _ = GlobalUnlock(handle);
            }
            Some(decoded)
        })();

        // SAFETY: Matches `OpenClipboard`.
        unsafe {
            let _ = CloseClipboard();
        }
        result
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Returns `true` if running elevated (Windows Administrator). Always `false` on macOS.
#[must_use]
pub fn is_current_process_elevated() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn CloseHandle(h_object: isize) -> i32;
        }
        #[link(name = "advapi32")]
        extern "system" {
            fn OpenProcessToken(
                process_handle: isize,
                desired_access: u32,
                token_handle: *mut isize,
            ) -> i32;
            fn GetTokenInformation(
                token_handle: isize,
                token_information_class: u32,
                token_information: *mut u32,
                token_information_length: u32,
                return_length: *mut u32,
            ) -> i32;
        }

        const TOKEN_QUERY: u32 = 0x0008;
        const TOKEN_ELEVATION_CLASS: u32 = 20;

        let mut token_handle: isize = 0;
        let opened =
            unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token_handle) };
        if opened == 0 || token_handle == 0 {
            return false;
        }

        let mut elevation: u32 = 0;
        let mut return_len: u32 = 0;
        let ok = unsafe {
            GetTokenInformation(
                token_handle,
                TOKEN_ELEVATION_CLASS,
                &mut elevation,
                std::mem::size_of::<u32>() as u32,
                &mut return_len,
            )
        };
        unsafe {
            let _ = CloseHandle(token_handle);
        }
        ok != 0 && elevation != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}
