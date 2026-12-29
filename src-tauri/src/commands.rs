//! Typed Tauri v2 IPC commands for Settings and Onboarding windows.
//!
//! Privacy invariants:
//! - Incoming API keys are immediately wrapped in `ZeroizingString` and persisted ONLY in
//!   Windows Credential Manager (`WindowsSecretStore`).
//! - Zero logging of API keys, raw/cleaned transcripts, search queries, dictionary words,
//!   or snippet payloads.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform::{
    check_mac_permissions, open_mac_permission_settings as open_mac_pane, platform_id,
    secret_store_label, MacPermissionsStatus, PlatformSecretStore,
};
use serde::{Deserialize, Deserializer, Serialize};
use tauri::{AppHandle, State, Wry};
use yap_audio::list_input_devices;
use yap_core::config::{
    AppConfig, DictionaryEntry, EngineMode, LanguageMode, OverlayStyle, ThemeMode, VibePreset,
};
use yap_core::identity::{APP_NAME, GROQ_API_KEY_SECRET_NAME};
use yap_core::insights::DictationInsights;
use yap_core::lexicon::indian_names_count;
use yap_core::pipeline::TranscriptionErrorPresentation;
use yap_core::security::{
    compare_release_version, ComponentHealth, ComponentStatus, FeatureFlags, HealthReport,
    UpdateCheckResult,
};
use yap_core::shortcut::ShortcutPreset;
use yap_core::snippets::{SnippetMatchMode, VoiceSnippet};
use yap_core::traits::{HistoryEntry, HistoryStore, SecretStore, ZeroizingString};
use yap_stt_cloud::validate_api_key;

use crate::pipeline::AppRuntimeState;
use crate::windows::{destroy_onboarding_window, open_onboarding_window, open_settings_window};

#[derive(Debug, Clone, Serialize)]
pub struct AppConfigDto {
    pub engine: EngineMode,
    pub language: LanguageMode,
    pub output_language: Option<String>,
    pub vibe: VibePreset,
    pub per_app_vibes: BTreeMap<String, VibePreset>,
    pub overlay_style: OverlayStyle,
    pub stt_model: String,
    pub stt_base_url: String,
    pub llm_base_url: String,
    pub llm_model: String,
    pub llm_fallback_model: Option<String>,
    pub custom_cleanup_prompt: Option<String>,
    pub selected_microphone: Option<String>,
    pub history_enabled: bool,
    pub indian_names_lexicon_enabled: bool,
    pub dictionary: Vec<DictionaryEntry>,
    pub snippets: Vec<VoiceSnippet>,
    pub hold_shortcut_display: String,
    pub hold_shortcut_preset: Option<String>,
    pub theme: ThemeMode,
    pub onboarding_completed: bool,
    pub display_name: Option<String>,
    pub local_model_id: Option<String>,
    pub local_idle_timeout_secs: u64,
    pub edit_mode_enabled: bool,
    pub voice_routing_enabled: bool,
    pub original_field_insertion_enabled: bool,
    pub uia_context_enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppStateDto {
    pub config: AppConfigDto,
    pub has_api_key: bool,
    pub indian_names_count: usize,
    pub paused: bool,
    pub app_name: String,
    pub version: String,
    pub history_count: usize,
    pub display_name: String,
    pub platform: String,
    pub mac_permissions: Option<MacPermissionsStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MicrophoneDto {
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActionResultDto {
    pub ok: bool,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApiKeyTestResultDto {
    pub ok: bool,
    pub message: String,
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateTalkPayload {
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub selected_microphone: Option<Option<String>>,
    pub language: Option<String>,
    pub overlay_style: Option<String>,
    pub stt_model: Option<String>,
    pub theme: Option<ThemeMode>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateAdvancedPayload {
    pub stt_base_url: String,
    pub llm_base_url: String,
    pub llm_model: String,
    pub llm_fallback_model: Option<String>,
    pub custom_cleanup_prompt: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdatePowerPayload {
    pub edit_mode_enabled: Option<bool>,
    pub voice_routing_enabled: Option<bool>,
    pub original_field_insertion_enabled: Option<bool>,
    pub uia_context_enabled: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportSnippetDto {
    pub trigger: String,
    pub replacement: String,
    pub match_mode: String,
}

/// Converts `AppConfig` + live metadata into the exact `AppStateDto` consumed by the Svelte UI.
#[must_use]
pub fn build_app_state_dto(state: &AppRuntimeState) -> AppStateDto {
    let cfg = state.snapshot_config();
    let has_api_key = PlatformSecretStore::new()
        .get_secret(GROQ_API_KEY_SECRET_NAME)
        .ok()
        .flatten()
        .is_some_and(|k| !k.trim().is_empty());
    let history_count = state.history.count().unwrap_or(0);
    let paused = state.paused.load(Ordering::Acquire);

    app_state_dto_from_parts(cfg, has_api_key, paused, history_count)
}

fn resolve_display_name(configured: Option<&str>) -> String {
    if let Some(name) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        return name.chars().take(48).collect();
    }
    if let Ok(env_user) = std::env::var("USERNAME").or_else(|_| std::env::var("USER")) {
        let trimmed = env_user.trim();
        if !trimmed.is_empty() {
            let first = trimmed
                .split([' ', '.', '_', '-'])
                .next()
                .unwrap_or(trimmed);
            let mut chars = first.chars();
            if let Some(c) = chars.next() {
                let mut out = c.to_uppercase().collect::<String>();
                out.push_str(&chars.as_str().to_lowercase());
                return out;
            }
        }
    }
    "there".to_owned()
}

#[must_use]
pub fn app_state_dto_from_parts(
    cfg: AppConfig,
    has_api_key: bool,
    paused: bool,
    history_count: usize,
) -> AppStateDto {
    let display_name = resolve_display_name(cfg.display_name.as_deref());
    let hold_shortcut_display = cfg.hold_shortcut.display_name();
    let hold_shortcut_preset = cfg
        .hold_shortcut
        .preset
        .map(|preset| preset.as_str().to_owned());

    let config = AppConfigDto {
        engine: cfg.engine,
        language: cfg.language,
        output_language: cfg.output_language,
        vibe: cfg.vibe,
        per_app_vibes: cfg.per_app_vibes,
        overlay_style: cfg.overlay_style,
        stt_model: cfg.stt_model,
        stt_base_url: cfg.stt_base_url,
        llm_base_url: cfg.llm_base_url,
        llm_model: cfg.llm_model,
        llm_fallback_model: cfg.llm_fallback_model,
        custom_cleanup_prompt: cfg.custom_cleanup_prompt,
        selected_microphone: cfg.selected_microphone,
        history_enabled: cfg.history_enabled,
        indian_names_lexicon_enabled: cfg.indian_names_lexicon_enabled,
        dictionary: cfg.dictionary,
        snippets: cfg.snippets,
        hold_shortcut_display,
        hold_shortcut_preset,
        theme: cfg.theme,
        onboarding_completed: cfg.onboarding_completed,
        display_name: cfg.display_name,
        local_model_id: cfg.local_model_id,
        local_idle_timeout_secs: cfg.local_idle_timeout_secs,
        edit_mode_enabled: cfg.edit_mode_enabled,
        voice_routing_enabled: cfg.voice_routing_enabled,
        original_field_insertion_enabled: cfg.original_field_insertion_enabled,
        uia_context_enabled: cfg.uia_context_enabled,
    };

    AppStateDto {
        config,
        has_api_key,
        indian_names_count: indian_names_count(),
        paused,
        app_name: APP_NAME.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        history_count,
        display_name,
        platform: platform_id().to_owned(),
        mac_permissions: check_mac_permissions(),
    }
}

pub fn parse_hotkey_preset(raw: &str) -> Result<ShortcutPreset, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "right_ctrl" => Ok(ShortcutPreset::RightCtrl),
        "right_alt" => Ok(ShortcutPreset::RightAlt),
        "right_shift" => Ok(ShortcutPreset::RightShift),
        "f5" => Ok(ShortcutPreset::F5),
        "ctrl_space" => Ok(ShortcutPreset::CtrlSpace),
        other => Err(format!("Unsupported hotkey preset '{other}'")),
    }
}

pub fn parse_language_mode(raw: &str) -> Result<LanguageMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(LanguageMode::Auto),
        "english" => Ok(LanguageMode::English),
        "hindi_devanagari" => Ok(LanguageMode::HindiDevanagari),
        "hinglish_roman" => Ok(LanguageMode::HinglishRoman),
        "hinglish_to_english" => Ok(LanguageMode::HinglishToEnglish),
        other => Err(format!("Unsupported language mode '{other}'")),
    }
}

pub fn parse_overlay_style(raw: &str) -> Result<OverlayStyle, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dynamic_notch" => Ok(OverlayStyle::DynamicNotch),
        "bottom_pill" => Ok(OverlayStyle::BottomPill),
        other => Err(format!("Unsupported overlay style '{other}'")),
    }
}

pub fn parse_vibe(raw: &str) -> Result<VibePreset, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "raw" => Ok(VibePreset::Raw),
        "clean" => Ok(VibePreset::Clean),
        "casual" => Ok(VibePreset::Casual),
        "formal" => Ok(VibePreset::Formal),
        other => Err(format!("Unsupported vibe '{other}'")),
    }
}

pub fn parse_snippet_match_mode(raw: &str) -> Result<SnippetMatchMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "exact_utterance" => Ok(SnippetMatchMode::ExactUtterance),
        "inline_phrase" => Ok(SnippetMatchMode::InlinePhrase),
        other => Err(format!("Unsupported snippet match mode '{other}'")),
    }
}

#[tauri::command]
pub fn get_app_state(state: State<'_, Arc<AppRuntimeState>>) -> AppStateDto {
    build_app_state_dto(&state)
}

#[tauri::command]
pub fn list_microphones() -> Result<Vec<MicrophoneDto>, String> {
    list_input_devices()
        .map(|devices| {
            devices
                .into_iter()
                .map(|d| MicrophoneDto {
                    name: d.name,
                    is_default: d.is_default,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn start_mic_test(
    state: State<'_, Arc<AppRuntimeState>>,
    device_name: Option<String>,
) -> Result<(), String> {
    state
        .inner()
        .start_mic_test(device_name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn stop_mic_test(state: State<'_, Arc<AppRuntimeState>>) {
    state.stop_mic_test();
}

#[tauri::command]
pub fn begin_hotkey_capture(state: State<'_, Arc<AppRuntimeState>>) -> Result<(), String> {
    state.begin_hotkey_capture().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_hotkey_capture(state: State<'_, Arc<AppRuntimeState>>) {
    state.cancel_hotkey_capture();
}

#[tauri::command]
pub fn set_hotkey_preset(
    state: State<'_, Arc<AppRuntimeState>>,
    preset: String,
) -> Result<AppStateDto, String> {
    let parsed = parse_hotkey_preset(&preset)?;
    state.set_hold_shortcut(parsed.binding());
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn update_talk_settings(
    state: State<'_, Arc<AppRuntimeState>>,
    payload: UpdateTalkPayload,
) -> Result<AppStateDto, String> {
    if let Some(mic) = payload.selected_microphone {
        state
            .set_selected_microphone(mic)
            .map_err(|e| e.to_string())?;
    }
    if let Some(lang) = payload.language {
        let parsed = parse_language_mode(&lang)?;
        state.set_language(parsed);
    }
    if let Some(style) = payload.overlay_style {
        let parsed = parse_overlay_style(&style)?;
        state.set_overlay_style(parsed);
    }
    if let Some(model) = payload.stt_model {
        let trimmed = model.trim();
        if trimmed.is_empty() {
            return Err("STT model cannot be empty".into());
        }
        state.set_stt_model(trimmed);
    }
    if let Some(theme) = payload.theme {
        state.set_theme(theme).map_err(|e| e.to_string())?;
    }
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn preview_notch(state: State<'_, Arc<AppRuntimeState>>) {
    state.preview_notch();
}

#[tauri::command]
pub fn set_vibe(
    state: State<'_, Arc<AppRuntimeState>>,
    vibe: String,
) -> Result<AppStateDto, String> {
    let parsed = parse_vibe(&vibe)?;
    state.set_vibe(parsed);
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn set_app_vibe(
    state: State<'_, Arc<AppRuntimeState>>,
    exe: String,
    vibe: String,
) -> Result<AppStateDto, String> {
    let parsed = parse_vibe(&vibe)?;
    state
        .set_app_vibe(&exe, parsed)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn remove_app_vibe(
    state: State<'_, Arc<AppRuntimeState>>,
    exe: String,
) -> Result<AppStateDto, String> {
    let _ = state.remove_app_vibe(&exe).map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn add_dictionary_word(
    state: State<'_, Arc<AppRuntimeState>>,
    term: String,
    phonetic_hint: Option<String>,
) -> Result<AppStateDto, String> {
    state
        .add_dictionary_word(&term, phonetic_hint.as_deref())
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn remove_dictionary_word(
    state: State<'_, Arc<AppRuntimeState>>,
    term: String,
) -> Result<AppStateDto, String> {
    let _ = state
        .remove_dictionary_word(&term)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn update_dictionary_word(
    state: State<'_, Arc<AppRuntimeState>>,
    old_term: String,
    term: String,
    phonetic_hint: Option<String>,
) -> Result<AppStateDto, String> {
    state
        .update_dictionary_word(&old_term, &term, phonetic_hint.as_deref())
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn import_dictionary_words(
    state: State<'_, Arc<AppRuntimeState>>,
    entries: Vec<DictionaryEntry>,
) -> Result<AppStateDto, String> {
    let _ = state
        .import_dictionary_words(&entries)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn set_indian_names_enabled(
    state: State<'_, Arc<AppRuntimeState>>,
    enabled: bool,
) -> Result<AppStateDto, String> {
    state
        .set_indian_names_enabled(enabled)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn add_snippet(
    state: State<'_, Arc<AppRuntimeState>>,
    trigger: String,
    replacement: String,
    match_mode: String,
) -> Result<AppStateDto, String> {
    let mode = parse_snippet_match_mode(&match_mode)?;
    state
        .add_or_update_snippet(&trigger, &replacement, mode)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn toggle_snippet(
    state: State<'_, Arc<AppRuntimeState>>,
    trigger: String,
    enabled: bool,
) -> Result<AppStateDto, String> {
    let _ = state
        .toggle_snippet(&trigger, enabled)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn remove_snippet(
    state: State<'_, Arc<AppRuntimeState>>,
    trigger: String,
) -> Result<AppStateDto, String> {
    let _ = state.remove_snippet(&trigger).map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn update_snippet(
    state: State<'_, Arc<AppRuntimeState>>,
    old_trigger: String,
    trigger: String,
    replacement: String,
    match_mode: String,
) -> Result<AppStateDto, String> {
    let mode = parse_snippet_match_mode(&match_mode)?;
    state
        .update_snippet(&old_trigger, &trigger, &replacement, mode)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn import_snippets(
    state: State<'_, Arc<AppRuntimeState>>,
    entries: Vec<ImportSnippetDto>,
) -> Result<AppStateDto, String> {
    let mut parsed = Vec::with_capacity(entries.len());
    for entry in entries {
        let mode = parse_snippet_match_mode(&entry.match_mode)?;
        parsed.push((entry.trigger, entry.replacement, mode));
    }
    let _ = state.import_snippets(&parsed).map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn get_insights(state: State<'_, Arc<AppRuntimeState>>) -> Result<DictationInsights, String> {
    let now_epoch_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    state
        .history
        .compute_insights(now_epoch_ms)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn search_history(
    state: State<'_, Arc<AppRuntimeState>>,
    query: String,
    limit: usize,
) -> Result<Vec<HistoryEntry>, String> {
    let bounded_limit = limit.clamp(1, 500);
    state
        .history
        .search(&query, bounded_limit)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn paste_history_entry(
    state: State<'_, Arc<AppRuntimeState>>,
    id: i64,
) -> Result<ActionResultDto, String> {
    let (ok, label) = state
        .paste_text_by_history_id(id)
        .map_err(|e| e.to_string())?;
    Ok(ActionResultDto { ok, label })
}

#[tauri::command]
pub fn undo_last_dictation(state: State<'_, Arc<AppRuntimeState>>) -> ActionResultDto {
    let (ok, label) = state.undo_last_dictation();
    ActionResultDto { ok, label }
}

#[tauri::command]
pub fn delete_history_entry(
    state: State<'_, Arc<AppRuntimeState>>,
    id: i64,
) -> Result<bool, String> {
    let deleted = state.history.delete(id).map_err(|e| e.to_string())?;
    if deleted {
        state.emit_state_changed();
    }
    Ok(deleted)
}

#[tauri::command]
pub fn clear_history(state: State<'_, Arc<AppRuntimeState>>) -> Result<usize, String> {
    let cleared = state.history.clear().map_err(|e| e.to_string())?;
    state.emit_state_changed();
    Ok(cleared)
}

#[tauri::command]
pub fn set_history_enabled(
    state: State<'_, Arc<AppRuntimeState>>,
    enabled: bool,
) -> Result<AppStateDto, String> {
    state
        .set_history_enabled(enabled)
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub async fn save_and_test_api_key(
    state: State<'_, Arc<AppRuntimeState>>,
    api_key: String,
) -> Result<ApiKeyTestResultDto, String> {
    // Wrap incoming secret immediately so it zeroizes on Drop (never logged).
    let trimmed = ZeroizingString::new(api_key.trim().to_owned());
    let _zero_raw = ZeroizingString::new(api_key);
    if trimmed.is_empty() {
        return Ok(ApiKeyTestResultDto {
            ok: false,
            message: "Enter an API key first.".into(),
        });
    }

    let base_url = state.snapshot_config().stt_base_url;
    match validate_api_key(trimmed.as_str(), &base_url).await {
        Ok(()) => {
            let store = PlatformSecretStore::new();
            if let Err(err) = store.set_secret(GROQ_API_KEY_SECRET_NAME, trimmed.as_str()) {
                return Ok(ApiKeyTestResultDto {
                    ok: false,
                    message: format!("Key is valid, but Windows Credential Manager failed: {err}"),
                });
            }
            state.clear_post_processor_cache();
            state.emit_state_changed();
            Ok(ApiKeyTestResultDto {
                ok: true,
                message: "Connected & saved in Windows Credential Manager.".into(),
            })
        }
        Err(err) => Ok(ApiKeyTestResultDto {
            ok: false,
            message: TranscriptionErrorPresentation::message_for_error(&err, true),
        }),
    }
}

#[tauri::command]
pub async fn test_stored_api_key(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<ApiKeyTestResultDto, String> {
    let store = PlatformSecretStore::new();
    let stored = match store.get_secret(GROQ_API_KEY_SECRET_NAME) {
        Ok(Some(key)) if !key.trim().is_empty() => key,
        Ok(_) => {
            return Ok(ApiKeyTestResultDto {
                ok: false,
                message: "No API key saved yet.".into(),
            });
        }
        Err(err) => {
            return Ok(ApiKeyTestResultDto {
                ok: false,
                message: format!("Credential Manager error: {err}"),
            });
        }
    };

    let base_url = state.snapshot_config().stt_base_url;
    match validate_api_key(stored.as_str(), &base_url).await {
        Ok(()) => Ok(ApiKeyTestResultDto {
            ok: true,
            message: "Connected successfully.".into(),
        }),
        Err(err) => Ok(ApiKeyTestResultDto {
            ok: false,
            message: TranscriptionErrorPresentation::message_for_error(&err, true),
        }),
    }
}

#[tauri::command]
pub fn delete_api_key(state: State<'_, Arc<AppRuntimeState>>) -> Result<AppStateDto, String> {
    PlatformSecretStore::new()
        .delete_secret(GROQ_API_KEY_SECRET_NAME)
        .map_err(|e| e.to_string())?;
    state.clear_post_processor_cache();
    state.emit_state_changed();
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn update_advanced_settings(
    state: State<'_, Arc<AppRuntimeState>>,
    payload: UpdateAdvancedPayload,
) -> Result<AppStateDto, String> {
    state
        .update_advanced_settings(
            &payload.stt_base_url,
            &payload.llm_base_url,
            &payload.llm_model,
            payload.llm_fallback_model.as_deref(),
            payload.custom_cleanup_prompt.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn update_power_settings(
    state: State<'_, Arc<AppRuntimeState>>,
    payload: UpdatePowerPayload,
) -> Result<AppStateDto, String> {
    state
        .set_power_settings(
            payload.edit_mode_enabled,
            payload.voice_routing_enabled,
            payload.original_field_insertion_enabled,
            payload.uia_context_enabled,
        )
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn complete_onboarding(
    app: AppHandle<Wry>,
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<(), String> {
    state.stop_mic_test();
    state.cancel_hotkey_capture();
    state
        .set_onboarding_completed(true)
        .map_err(|e| e.to_string())?;
    destroy_onboarding_window(&app);
    Ok(())
}

#[tauri::command]
pub fn open_settings(
    app: AppHandle<Wry>,
    state: State<'_, Arc<AppRuntimeState>>,
    tab: Option<String>,
) -> Result<(), String> {
    open_settings_window(&app, state.inner(), tab.as_deref())
}

#[tauri::command]
pub fn open_onboarding(
    app: AppHandle<Wry>,
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<(), String> {
    open_onboarding_window(&app, state.inner())
}

#[tauri::command]
pub fn set_display_name(
    state: State<'_, Arc<AppRuntimeState>>,
    name: Option<String>,
) -> Result<AppStateDto, String> {
    state
        .set_display_name(name.as_deref())
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn toggle_paused(state: State<'_, Arc<AppRuntimeState>>) -> AppStateDto {
    let _ = state.toggle_paused();
    state.emit_state_changed();
    build_app_state_dto(&state)
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalWorkerStatusDto {
    pub running: bool,
    pub model_id: Option<String>,
    pub idle_timeout_secs: u64,
}

#[tauri::command]
pub fn list_local_models(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<Vec<yap_stt_local::LocalModelStatus>, String> {
    let base_dir = yap_stt_local::default_models_dir().map_err(|e| e.to_string())?;
    let active_id = state.snapshot_config().local_model_id;
    Ok(yap_stt_local::catalog::list_model_statuses(
        &base_dir,
        active_id.as_deref(),
    ))
}

#[tauri::command]
pub fn download_local_model(
    app: AppHandle<Wry>,
    state: State<'_, Arc<AppRuntimeState>>,
    model_id: String,
) -> Result<(), String> {
    let spec = yap_stt_local::find_model_spec(&model_id)
        .ok_or_else(|| format!("Unknown offline model '{model_id}'"))?;
    let base_dir = yap_stt_local::default_models_dir().map_err(|e| e.to_string())?;
    let cancel = state.register_download_cancel(spec.id);
    let state_clone = Arc::clone(state.inner());
    let spec_id = spec.id.to_owned();

    tauri::async_runtime::spawn(async move {
        use tauri::Emitter;
        let dl_client = match reqwest::Client::builder()
            .pool_max_idle_per_host(0)
            .user_agent(format!("{APP_NAME}/{}", env!("CARGO_PKG_VERSION")))
            .build()
        {
            Ok(c) => c,
            Err(err) => {
                state_clone.clear_download_cancel(&spec_id);
                let _ = app.emit(
                    "yap://model-download-progress",
                    &yap_stt_local::DownloadProgress {
                        model_id: spec_id,
                        phase: yap_stt_local::DownloadPhase::Error,
                        downloaded_bytes: 0,
                        total_bytes: None,
                        message: Some(format!("Failed initializing downloader: {err}")),
                    },
                );
                state_clone.reclaim_idle_memory();
                return;
            }
        };

        let app_emit = app.clone();
        let res = yap_stt_local::download_and_install_model(
            &dl_client,
            &base_dir,
            spec,
            cancel,
            move |progress| {
                let _ = app_emit.emit("yap://model-download-progress", &progress);
            },
        )
        .await;
        drop(dl_client);
        state_clone.clear_download_cancel(&spec_id);
        match res {
            Ok(_) => {
                // Auto-select the first installed model if none was selected yet.
                let cfg = state_clone.snapshot_config();
                if cfg.local_model_id.is_none() {
                    let _ = state_clone.set_engine_mode(cfg.engine, Some(&spec_id));
                } else {
                    state_clone.emit_state_changed();
                }
            }
            Err(yap_core::traits::YapError::Cancelled) => {
                state_clone.emit_state_changed();
            }
            Err(err) => {
                let _ = app.emit(
                    "yap://model-download-progress",
                    &yap_stt_local::DownloadProgress {
                        model_id: spec_id,
                        phase: yap_stt_local::DownloadPhase::Error,
                        downloaded_bytes: 0,
                        total_bytes: None,
                        message: Some(err.to_string()),
                    },
                );
            }
        }
        state_clone.reclaim_idle_memory();
    });

    Ok(())
}

#[tauri::command]
pub fn cancel_local_model_download(
    state: State<'_, Arc<AppRuntimeState>>,
    model_id: String,
) -> bool {
    state.cancel_model_download(&model_id)
}

#[tauri::command]
pub fn delete_local_model(
    state: State<'_, Arc<AppRuntimeState>>,
    model_id: String,
) -> Result<AppStateDto, String> {
    let base_dir = yap_stt_local::default_models_dir().map_err(|e| e.to_string())?;
    let cfg = state.snapshot_config();
    if cfg.local_model_id.as_deref() == Some(model_id.trim()) {
        state.shutdown_local_worker();
    }
    yap_stt_local::delete_model(&base_dir, &model_id).map_err(|e| e.to_string())?;
    if cfg.local_model_id.as_deref() == Some(model_id.trim()) {
        let next_engine = if cfg.engine == EngineMode::Local {
            EngineMode::Cloud
        } else {
            cfg.engine
        };
        let _ = state.set_engine_mode(next_engine, Some(""));
    } else {
        state.emit_state_changed();
    }
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn set_engine_mode(
    state: State<'_, Arc<AppRuntimeState>>,
    engine: EngineMode,
    local_model_id: Option<String>,
) -> Result<AppStateDto, String> {
    if let Some(id) = local_model_id.as_deref() {
        let trimmed = id.trim();
        if !trimmed.is_empty() && yap_stt_local::find_model_spec(trimmed).is_none() {
            return Err(format!("Unknown offline model '{trimmed}'"));
        }
    }
    state
        .set_engine_mode(engine, local_model_id.as_deref())
        .map_err(|e| e.to_string())?;
    Ok(build_app_state_dto(&state))
}

#[tauri::command]
pub fn get_local_worker_status(state: State<'_, Arc<AppRuntimeState>>) -> LocalWorkerStatusDto {
    let (running, model_id, idle_timeout_secs) = state.local_worker_status();
    LocalWorkerStatusDto {
        running,
        model_id,
        idle_timeout_secs,
    }
}

/// Builds a secret-free health diagnostics report for `--health` and `get_health_status`.
#[must_use]
pub fn build_health_report(state: Option<&AppRuntimeState>) -> HealthReport {
    let cfg = match state {
        Some(s) => s.snapshot_config(),
        None => yap_storage::SettingsStore::default_location()
            .and_then(|st| st.load())
            .unwrap_or_default(),
    };

    let mic_component = match list_input_devices() {
        Ok(devices) if !devices.is_empty() => ComponentHealth {
            name: "microphone".into(),
            status: ComponentStatus::Ok,
            detail: format!("{} input device(s) available", devices.len()),
        },
        Ok(_) => ComponentHealth {
            name: "microphone".into(),
            status: ComponentStatus::Unavailable,
            detail: "No microphone input devices detected".into(),
        },
        Err(_) => ComponentHealth {
            name: "microphone".into(),
            status: ComponentStatus::Unavailable,
            detail: "Unable to enumerate audio input devices".into(),
        },
    };

    let has_key = PlatformSecretStore::new()
        .get_secret(GROQ_API_KEY_SECRET_NAME)
        .ok()
        .flatten()
        .is_some_and(|k| !k.trim().is_empty());
    let vault_label = secret_store_label();
    let creds_component = ComponentHealth {
        name: "credential_manager".into(),
        status: if has_key {
            ComponentStatus::Ok
        } else {
            ComponentStatus::Degraded
        },
        detail: if has_key {
            format!("API key present in {vault_label}")
        } else {
            "No API key configured yet (cloud mode needs a key)".into()
        },
    };

    let db_ok = match state {
        Some(s) => s.history.count().is_ok(),
        None => yap_storage::SqliteHistoryStore::open_default()
            .and_then(|db| db.count())
            .is_ok(),
    };
    let db_component = ComponentHealth {
        name: "history_db".into(),
        status: if db_ok {
            ComponentStatus::Ok
        } else {
            ComponentStatus::Unavailable
        },
        detail: if db_ok {
            "SQLite text-only store ready".into()
        } else {
            "History database unavailable".into()
        },
    };

    let local_ok = match yap_stt_local::default_models_dir() {
        Ok(dir) => yap_stt_local::model_catalog()
            .iter()
            .any(|spec| yap_stt_local::is_model_installed(&dir, spec)),
        Err(_) => false,
    };
    let local_component = ComponentHealth {
        name: "local_stt".into(),
        status: if local_ok {
            ComponentStatus::Ok
        } else {
            ComponentStatus::Degraded
        },
        detail: if local_ok {
            "Offline model installed".into()
        } else {
            "No offline model downloaded (cloud-only)".into()
        },
    };

    let endpoint_ok = yap_core::config::normalize_base_url(&cfg.stt_base_url).is_ok();
    let cloud_component = ComponentHealth {
        name: "cloud_endpoint".into(),
        status: if endpoint_ok {
            ComponentStatus::Ok
        } else {
            ComponentStatus::Unavailable
        },
        detail: if endpoint_ok {
            "Cloud endpoint URL passes HTTPS transport policy".into()
        } else {
            "Cloud endpoint URL rejected by HTTPS transport policy".into()
        },
    };

    HealthReport::from_components(
        env!("CARGO_PKG_VERSION"),
        vec![
            mic_component,
            creds_component,
            db_component,
            local_component,
            cloud_component,
        ],
    )
}

#[tauri::command]
pub fn get_health_status(state: State<'_, Arc<AppRuntimeState>>) -> HealthReport {
    build_health_report(Some(&state))
}

#[tauri::command]
pub fn get_feature_flags(state: State<'_, Arc<AppRuntimeState>>) -> FeatureFlags {
    state.snapshot_config().feature_flags
}

#[tauri::command]
pub fn get_mac_permissions() -> Option<MacPermissionsStatus> {
    check_mac_permissions()
}

#[tauri::command]
pub fn open_mac_permission_settings(pane: String) -> Result<(), String> {
    open_mac_pane(&pane)
}

#[tauri::command]
pub async fn check_for_updates(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<UpdateCheckResult, String> {
    let cfg = state.snapshot_config();
    if !cfg.feature_flags.auto_update_check {
        return Err("Update checks are disabled by feature flag.".into());
    }

    let url = "https://api.github.com/repos/Saksham-kasera/yap/releases/latest";
    let resp = state
        .http_client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| "Could not reach release server.".to_owned())?;

    if !resp.status().is_success() {
        return Err(format!(
            "Release check returned HTTP {}.",
            resp.status().as_u16()
        ));
    }

    #[derive(Deserialize)]
    struct ReleaseMeta {
        tag_name: String,
        html_url: Option<String>,
    }

    let meta: ReleaseMeta = resp
        .json()
        .await
        .map_err(|_| "Invalid release metadata response.".to_owned())?;

    compare_release_version(env!("CARGO_PKG_VERSION"), &meta.tag_name, meta.html_url)
        .ok_or_else(|| "Release version tag is not valid SemVer.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dto_and_parsers_match_frontend_ipc_contract() {
        let cfg = AppConfig::default();
        let dto = app_state_dto_from_parts(cfg, false, false, 12);
        assert_eq!(dto.app_name, APP_NAME);
        assert_eq!(dto.config.theme, ThemeMode::System);
        assert!(!dto.config.onboarding_completed);
        let (expected_display, expected_preset) = if cfg!(target_os = "macos") {
            ("Right Option", Some("right_alt"))
        } else {
            ("Right Ctrl", Some("right_ctrl"))
        };
        assert_eq!(dto.config.hold_shortcut_display, expected_display);
        assert_eq!(dto.config.hold_shortcut_preset.as_deref(), expected_preset);
        assert!(!dto.platform.is_empty());
        assert_eq!(dto.history_count, 12);
        assert!(dto.indian_names_count > 5_000);

        let serialized = serde_json::to_string(&dto).unwrap();
        assert!(!serialized.contains("api_key_value"));
        assert!(serialized.contains("\"theme\":\"system\""));
        assert!(serialized.contains("\"onboarding_completed\":false"));

        assert_eq!(
            parse_hotkey_preset("ctrl_space").unwrap(),
            ShortcutPreset::CtrlSpace
        );
        assert!(parse_hotkey_preset("unknown").is_err());

        assert_eq!(
            parse_language_mode("hinglish_to_english").unwrap(),
            LanguageMode::HinglishToEnglish
        );
        assert!(parse_language_mode("klingon").is_err());

        assert_eq!(
            parse_overlay_style("bottom_pill").unwrap(),
            OverlayStyle::BottomPill
        );
        assert_eq!(parse_vibe("formal").unwrap(), VibePreset::Formal);
        assert_eq!(
            parse_snippet_match_mode("inline_phrase").unwrap(),
            SnippetMatchMode::InlinePhrase
        );
    }

    #[test]
    fn talk_payload_distinguishes_omitted_vs_null_microphone() {
        let omitted: UpdateTalkPayload = serde_json::from_str(r#"{"language":"english"}"#).unwrap();
        assert_eq!(omitted.selected_microphone, None);

        let cleared: UpdateTalkPayload =
            serde_json::from_str(r#"{"selected_microphone":null}"#).unwrap();
        assert_eq!(cleared.selected_microphone, Some(None));

        let named: UpdateTalkPayload =
            serde_json::from_str(r#"{"selected_microphone":"Blue Yeti"}"#).unwrap();
        assert_eq!(
            named.selected_microphone,
            Some(Some("Blue Yeti".to_owned()))
        );
    }

    #[test]
    fn advanced_url_validation_and_onboarding_dto_roundtrip() {
        use yap_core::config::normalize_base_url;

        assert!(normalize_base_url("https://api.groq.com/openai/v1/").is_ok());
        assert!(normalize_base_url("http://127.0.0.1:11434/v1").is_ok());
        assert!(normalize_base_url("http://remote.example.com/v1").is_err());

        let cfg = AppConfig {
            onboarding_completed: true,
            theme: ThemeMode::Dark,
            ..AppConfig::default()
        };
        let dto = app_state_dto_from_parts(cfg, true, false, 0);
        assert!(dto.config.onboarding_completed);
        assert_eq!(dto.config.theme, ThemeMode::Dark);
        assert!(dto.has_api_key);

        let import_item: ImportSnippetDto = serde_json::from_str(
            r#"{"trigger":"my email","replacement":"user@example.com","match_mode":"exact_utterance"}"#,
        )
        .unwrap();
        assert_eq!(import_item.trigger, "my email");
        assert_eq!(
            parse_snippet_match_mode(&import_item.match_mode).unwrap(),
            SnippetMatchMode::ExactUtterance
        );
    }

    #[test]
    fn phase_6_power_flags_default_safely_and_round_trip_in_dto() {
        let default_dto = app_state_dto_from_parts(AppConfig::default(), false, false, 0);
        assert!(default_dto.config.edit_mode_enabled);
        assert!(default_dto.config.voice_routing_enabled);
        assert!(!default_dto.config.original_field_insertion_enabled);
        assert!(!default_dto.config.uia_context_enabled);

        let serialized = serde_json::to_string(&default_dto).unwrap();
        assert!(serialized.contains("\"edit_mode_enabled\":true"));
        assert!(serialized.contains("\"voice_routing_enabled\":true"));
        assert!(serialized.contains("\"original_field_insertion_enabled\":false"));
        assert!(serialized.contains("\"uia_context_enabled\":false"));

        let custom_cfg = AppConfig {
            edit_mode_enabled: false,
            voice_routing_enabled: false,
            original_field_insertion_enabled: true,
            uia_context_enabled: true,
            ..AppConfig::default()
        };
        let custom_dto = app_state_dto_from_parts(custom_cfg, true, false, 5);
        assert!(!custom_dto.config.edit_mode_enabled);
        assert!(!custom_dto.config.voice_routing_enabled);
        assert!(custom_dto.config.original_field_insertion_enabled);
        assert!(custom_dto.config.uia_context_enabled);

        let partial: UpdatePowerPayload =
            serde_json::from_str(r#"{"uia_context_enabled":true}"#).unwrap();
        assert_eq!(partial.edit_mode_enabled, None);
        assert_eq!(partial.voice_routing_enabled, None);
        assert_eq!(partial.original_field_insertion_enabled, None);
        assert_eq!(partial.uia_context_enabled, Some(true));

        let full: UpdatePowerPayload = serde_json::from_str(
            r#"{"edit_mode_enabled":false,"voice_routing_enabled":true,"original_field_insertion_enabled":true,"uia_context_enabled":false}"#,
        )
        .unwrap();
        assert_eq!(full.edit_mode_enabled, Some(false));
        assert_eq!(full.voice_routing_enabled, Some(true));
        assert_eq!(full.original_field_insertion_enabled, Some(true));
        assert_eq!(full.uia_context_enabled, Some(false));
    }
}
