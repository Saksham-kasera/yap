//! macOS privacy permission inspection and allowlisted System Settings deep links.

use serde::{Deserialize, Serialize};

/// Current macOS permission snapshot needed for global hotkeys, pasting, and audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacPermissionsStatus {
    pub accessibility: bool,
    pub input_monitoring: bool,
    /// `"authorized"`, `"denied"`, `"not_determined"`, or `"unknown"`.
    pub microphone: &'static str,
}

impl Default for MacPermissionsStatus {
    fn default() -> Self {
        Self {
            accessibility: false,
            input_monitoring: false,
            microphone: "unknown",
        }
    }
}

/// Maps an allowlisted permission slug to its macOS System Settings privacy deep link.
#[must_use]
pub fn resolve_permission_settings_url(pane: &str) -> Option<&'static str> {
    match pane.trim().to_ascii_lowercase().as_str() {
        "accessibility" => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        }
        "input_monitoring" => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
        }
        "microphone" => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        }
        _ => None,
    }
}

/// Reads current macOS Accessibility, Input Monitoring, and Microphone authorization states.
#[must_use]
pub fn check_mac_permissions() -> MacPermissionsStatus {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn yap_mac_check_permissions(
                out_accessibility: *mut bool,
                out_input_monitoring: *mut bool,
                out_microphone: *mut i32,
            );
        }
        let mut accessibility = false;
        let mut input_monitoring = false;
        let mut mic_code: i32 = -1;
        // SAFETY: Valid stack pointers matching the C ABI signature.
        unsafe {
            yap_mac_check_permissions(&mut accessibility, &mut input_monitoring, &mut mic_code);
        }
        let microphone = match mic_code {
            0 => "not_determined",
            1 => "denied",
            2 => "authorized",
            _ => "unknown",
        };
        MacPermissionsStatus {
            accessibility,
            input_monitoring,
            microphone,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        MacPermissionsStatus::default()
    }
}

/// Prompts macOS permission APIs (if applicable) and opens the matching System Settings pane.
pub fn open_mac_permission_settings(pane: &str) -> Result<(), String> {
    let url = resolve_permission_settings_url(pane)
        .ok_or_else(|| format!("Unsupported macOS permission pane '{pane}'"))?;

    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        extern "C" {
            fn yap_mac_request_accessibility();
            fn yap_mac_request_input_monitoring() -> bool;
            fn yap_mac_open_url(url_utf8: *const std::ffi::c_char) -> bool;
        }
        let normalized = pane.trim().to_ascii_lowercase();
        // SAFETY: Standard Apple permission prompt and NSWorkspace openURL calls.
        unsafe {
            if normalized == "accessibility" {
                yap_mac_request_accessibility();
            } else if normalized == "input_monitoring" {
                let _ = yap_mac_request_input_monitoring();
            }
            let c_url = CString::new(url).map_err(|_| "Invalid URL".to_owned())?;
            if yap_mac_open_url(c_url.as_ptr()) {
                Ok(())
            } else {
                Err("Failed to open System Settings".to_owned())
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = url;
        Err("macOS System Settings are only available on macOS".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlisted_permission_urls_reject_arbitrary_schemes() {
        assert_eq!(
            resolve_permission_settings_url("accessibility"),
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        );
        assert_eq!(
            resolve_permission_settings_url("INPUT_MONITORING"),
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
        );
        assert_eq!(
            resolve_permission_settings_url("microphone"),
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        );
        assert_eq!(resolve_permission_settings_url("file:///etc/passwd"), None);
        assert_eq!(resolve_permission_settings_url("../admin"), None);
    }
}
