//! Windows OS integration (WH_KEYBOARD_LL hook, text insertion, credentials, power) for Yap.
//!
//! Safety & privacy invariants:
//! - Never run as Administrator (no UAC elevation).
//! - Never log clipboard contents, password-field text, transcripts, or API keys.
//! - Zeroize secret buffers on drop.

pub mod credentials;
pub mod hook;
pub mod insert;
pub mod memory;
pub mod overlay;
pub mod power;
pub mod routing_win;
pub mod sound;
pub mod uia_context;

pub use credentials::WindowsSecretStore;
pub use hook::{
    classify_key_message, is_injected_event, map_virtual_key, KeyHookEvent, KeyboardHook,
    MappedKey, ModifierKey, ModifierSide,
};
pub use insert::{
    build_unicode_key_events, encode_utf16_null_terminated, encode_utf16_units,
    evaluate_pre_insert_gate, is_hglobal_clipboard_format, should_attempt_original_window_restore,
    should_restore_clipboard, ClipboardRestoreDecision, ClipboardSnapshot, InsertionConfig,
    UnicodeKeyAction, WindowsTextInserter,
};
pub use memory::trim_process_memory;
pub use overlay::{
    enable_per_monitor_dpi_awareness, measure_tabular_timer_width, rasterize_text_mask,
    render_notch_frame, rgba_premultiplied_to_bgra, NotchOverlay, NotchOverlayHandle, TextMask,
};
pub use power::{
    classify_power_broadcast, extract_exe_name, foreground_window_info, process_name_for_pid,
    ForegroundWindowInfo, PowerEvent, PowerMonitor,
};
pub use routing_win::{
    activate_window_for_routing, clear_launchable_apps_cache, friendly_app_display_name,
    infer_known_process_name, launch_app_and_wait_for_window, launch_target_path_or_uri,
    list_launchable_apps, list_running_route_apps, open_google_search, percent_encode_query,
    resolve_safe_user_file_in_roots, resolve_safe_user_file_or_folder,
};
pub use sound::{build_cue_wav, play_cue, SoundCue};
pub use uia_context::{
    capture_focused_uia_context, capture_selected_text, normalize_selected_text,
    probe_focused_uia_session, UiAutomationContext, UiaSessionProbe, MAX_CONTEXT_SUMMARY_CHARS,
    MAX_SELECTED_TEXT_CHARS,
};
