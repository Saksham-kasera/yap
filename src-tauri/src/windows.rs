//! Destroy-on-close Tauri v2 WebView2 window manager for Settings and Onboarding.
//!
//! Memory invariant (< 30 MB idle RAM):
//! - Zero WebView2 windows are created at normal daemon startup (`tauri.conf.json` has `"windows": []`).
//! - Windows are created lazily via `WebviewWindowBuilder` only when requested.
//! - NEVER call `api.prevent_close()` or `.hide()` on close: closing a window destroys the
//!   WebView2 instance completely so `msedgewebview2.exe` exits and RAM drops back to ~4.4 MB.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry};
use yap_core::identity::APP_NAME;

use crate::pipeline::AppRuntimeState;

pub const WINDOW_SETTINGS: &str = "settings";
pub const WINDOW_ONBOARDING: &str = "onboarding";

/// Normalizes an optional settings tab name to a valid allowlisted tab slug.
#[must_use]
pub fn normalize_settings_tab(raw: Option<&str>) -> &'static str {
    match raw
        .map(str::trim)
        .unwrap_or("home")
        .to_ascii_lowercase()
        .as_str()
    {
        "home" => "home",
        "talk" => "talk",
        "insights" => "insights",
        "dictionary" | "words" => "dictionary",
        "snippets" => "snippets",
        "vibe" => "vibe",
        "history" => "history",
        "privacy" => "privacy",
        _ => "home",
    }
}

/// Opens (or focuses & navigates) the destroy-on-close Settings window.
pub fn open_settings_window(
    app: &AppHandle<Wry>,
    state: &Arc<AppRuntimeState>,
    initial_tab: Option<&str>,
) -> Result<(), String> {
    let tab = normalize_settings_tab(initial_tab);
    state.cancel_scheduled_reclaim();

    if let Some(existing) = app.get_webview_window(WINDOW_SETTINGS) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        let _ = existing.emit("yap://navigate", tab);
        return Ok(());
    }

    let url = WebviewUrl::App(PathBuf::from(format!("index.html?view=settings&tab={tab}")));
    let window = WebviewWindowBuilder::new(app, WINDOW_SETTINGS, url)
        .title(APP_NAME)
        .inner_size(960.0, 660.0)
        .min_inner_size(800.0, 540.0)
        .center()
        .build()
        .map_err(|e| format!("Failed to open {APP_NAME} Settings window: {e}"))?;

    let state_for_close = Arc::clone(state);
    let app_for_close = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { .. } => {
            // Do NOT call api.prevent_close() or .hide(): allow full WebView2 destruction.
            state_for_close.stop_mic_test();
            state_for_close.cancel_hotkey_capture();
        }
        WindowEvent::Destroyed => {
            state_for_close.stop_mic_test();
            state_for_close.cancel_hotkey_capture();
            if app_for_close.get_webview_window(WINDOW_SETTINGS).is_none()
                && app_for_close
                    .get_webview_window(WINDOW_ONBOARDING)
                    .is_none()
            {
                state_for_close.reclaim_idle_memory();
                state_for_close.schedule_idle_memory_reclaim(Duration::from_secs(2));
            }
        }
        _ => {}
    });

    Ok(())
}

/// Opens (or focuses) the destroy-on-close 3-screen Onboarding window.
pub fn open_onboarding_window(
    app: &AppHandle<Wry>,
    state: &Arc<AppRuntimeState>,
) -> Result<(), String> {
    state.cancel_scheduled_reclaim();
    if let Some(existing) = app.get_webview_window(WINDOW_ONBOARDING) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let url = WebviewUrl::App(PathBuf::from("index.html?view=onboarding"));
    let title = format!("Welcome to {APP_NAME}");
    let window = WebviewWindowBuilder::new(app, WINDOW_ONBOARDING, url)
        .title(&title)
        .inner_size(740.0, 560.0)
        .min_inner_size(640.0, 500.0)
        .center()
        .build()
        .map_err(|e| format!("Failed to open {APP_NAME} Onboarding window: {e}"))?;

    let state_for_close = Arc::clone(state);
    let app_for_close = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { .. } => {
            // Do NOT call api.prevent_close() or .hide(): allow full WebView2 destruction.
            state_for_close.stop_mic_test();
            state_for_close.cancel_hotkey_capture();
        }
        WindowEvent::Destroyed => {
            state_for_close.stop_mic_test();
            state_for_close.cancel_hotkey_capture();
            if app_for_close.get_webview_window(WINDOW_SETTINGS).is_none()
                && app_for_close
                    .get_webview_window(WINDOW_ONBOARDING)
                    .is_none()
            {
                state_for_close.reclaim_idle_memory();
                state_for_close.schedule_idle_memory_reclaim(Duration::from_secs(2));
            }
        }
        _ => {}
    });

    Ok(())
}

/// Destroys the Onboarding window if currently open (used after completing onboarding).
pub fn destroy_onboarding_window(app: &AppHandle<Wry>) {
    if let Some(existing) = app.get_webview_window(WINDOW_ONBOARDING) {
        let _ = existing.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_settings_tab_falls_back_safely_to_home() {
        assert_eq!(normalize_settings_tab(None), "home");
        assert_eq!(normalize_settings_tab(Some("HOME")), "home");
        assert_eq!(normalize_settings_tab(Some("talk")), "talk");
        assert_eq!(normalize_settings_tab(Some("INSIGHTS")), "insights");
        assert_eq!(normalize_settings_tab(Some("dictionary")), "dictionary");
        assert_eq!(normalize_settings_tab(Some(" words ")), "dictionary");
        assert_eq!(normalize_settings_tab(Some("snippets")), "snippets");
        assert_eq!(normalize_settings_tab(Some("VIBE")), "vibe");
        assert_eq!(normalize_settings_tab(Some("history")), "history");
        assert_eq!(normalize_settings_tab(Some("privacy")), "privacy");
        assert_eq!(normalize_settings_tab(Some("../evil")), "home");
    }
}
