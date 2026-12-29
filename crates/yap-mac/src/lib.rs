//! Native macOS OS integration for Yap (`CGEventTap`, `AXUIElement`, Keychain,
//! `NSPasteboard`, `NSWorkspace`, and non-activating `NSPanel` Dynamic Island overlay).
//!
//! Safety & privacy invariants:
//! - Secrets live exclusively in macOS Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`).
//! - Password fields hard-blocked via `IsSecureEventInputEnabled()` AND `AXSecureTextField`.
//! - Never logs clipboard contents, password-field text, transcripts, file paths, or API keys.
//! - Zero `WKWebView` for the overlay; 0% idle CPU when hidden.

pub mod credentials;
pub mod hook;
pub mod insert;
pub mod memory;
pub mod overlay;
pub mod permissions;
pub mod power;
pub mod routing_mac;
pub mod uia_context;

pub use credentials::MacSecretStore;
pub use hook::{map_mac_keycode, KeyHookEvent, KeyboardHook, MappedKey, ModifierKey, ModifierSide};
pub use insert::{
    evaluate_pre_insert_gate, read_clipboard_unicode_text, send_undo_shortcut,
    should_restore_clipboard, ClipboardRestoreDecision, ClipboardSnapshot, InsertionConfig,
    MacTextInserter,
};
pub use memory::trim_process_memory;
pub use overlay::{
    enable_per_monitor_dpi_awareness, rasterize_text_mask, render_notch_frame, NotchOverlay,
    NotchOverlayHandle, TextMask,
};
pub use permissions::{
    check_mac_permissions, open_mac_permission_settings, resolve_permission_settings_url,
    MacPermissionsStatus,
};
pub use power::{PowerEvent, PowerMonitor};
pub use routing_mac::{
    activate_window_for_routing, clear_launchable_apps_cache, friendly_app_display_name,
    launch_app_and_wait_for_window, launch_target_path_or_uri, list_launchable_apps,
    list_running_route_apps, open_google_search, percent_encode_query,
    resolve_safe_user_file_in_roots, resolve_safe_user_file_or_folder, scan_app_bundles_in_dir,
};
pub use uia_context::{
    normalize_selected_text, probe_focused_uia_session, UiAutomationContext, UiaSessionProbe,
    MAX_CONTEXT_SUMMARY_CHARS, MAX_SELECTED_TEXT_CHARS,
};
