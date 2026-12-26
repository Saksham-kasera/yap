//! Phase 1 end-to-end dictation pipeline coordinator.
//!
//! Privacy & performance invariants:
//! - Audio lives strictly in RAM (`AudioBuffer`) and is dropped/zeroized immediately after
//!   transcription or cancellation.
//! - Zero logging of raw audio, transcripts, LLM prompts/responses, clipboard contents, or API keys.
//! - Event loop blocks on `mpsc::Receiver::recv()` when idle (~0% CPU) and drops the WASAPI
//!   capture stream immediately on stop/cancel.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Wry};
use tokio::runtime::Runtime;
use tokio::sync::watch;
use yap_audio::{ActiveRecording, AudioRecorder, CaptureConfig};
use yap_core::config::{
    normalize_base_url, AppConfig, DictionaryEntry, EngineMode, LanguageMode, OverlayStyle,
    ThemeMode, VibePreset,
};
use yap_core::identity::GROQ_API_KEY_SECRET_NAME;
use yap_core::insertion::transcript_text_for_insertion;
use yap_core::lexicon::match_indian_names;
use yap_core::pipeline::{should_fallback_to_local, TranscriptionErrorPresentation};
use yap_core::prompts::build_stt_prompt;
use yap_core::routing::{VoiceRouteDestination, VoiceRouting};
use yap_core::shortcut::{
    DictationShortcutAction, DictationShortcutSessionController, ShortcutBinding,
    ShortcutInputEvent, ShortcutInputState, ShortcutMatcher, ShortcutModifiers, VK_ESCAPE,
    VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
};
use yap_core::snippets::{
    apply_snippets, normalize_snippet_trigger, SnippetExpansion, SnippetMatchMode, VoiceSnippet,
};
use yap_core::traits::{
    CleanupRequest, EditModeRequest, HistoryStore, InsertionOutcome, NewHistoryEntry,
    PostProcessor, SecretStore, TargetSnapshot, TextInserter, Transcriber, TranscriptionRequest,
    YapError,
};
use yap_core::transcript::parse_transcript_commands;
use yap_storage::{SettingsStore, SqliteHistoryStore};
use yap_stt_cloud::{
    GroqPostProcessor, GroqPostProcessorConfig, GroqTranscriber, GroqTranscriberConfig,
};
use yap_stt_local::{
    default_models_dir, find_model_spec, is_model_installed, model_install_dir,
    resolve_worker_exe_path, LocalTranscriber, LocalTranscriberConfig,
};
use yap_win::{
    activate_window_for_routing, clear_launchable_apps_cache, launch_app_and_wait_for_window,
    launch_target_path_or_uri, list_launchable_apps, list_running_route_apps, open_google_search,
    probe_focused_uia_session, resolve_safe_user_file_or_folder, KeyHookEvent, KeyboardHook,
    MappedKey, ModifierKey, ModifierSide, NotchOverlay, NotchOverlayHandle, PowerEvent,
    PowerMonitor, UiaSessionProbe, WindowsSecretStore, WindowsTextInserter,
};

use crate::tray::TrayMenuHandles;
use crate::windows::{WINDOW_ONBOARDING, WINDOW_SETTINGS};

#[derive(Debug, Clone, Serialize)]
struct MicLevelPayload {
    rms: f32,
}

#[derive(Debug, Clone, Serialize)]
struct HotkeyCapturedPayload {
    display: Option<String>,
    cancelled: bool,
}

/// Cached shared `GroqPostProcessor` instance so `TemperatureCapabilityCache` (7-day TTL)
/// and `LLMCooldownManager` (429 circuit breaker) persist across dictations.
struct CachedPostProcessor {
    config_fingerprint: u64,
    processor: Arc<GroqPostProcessor>,
}

/// Shared runtime state accessible from the tray menu, Tauri IPC commands, and dictation worker.
pub struct AppRuntimeState {
    pub config: RwLock<AppConfig>,
    pub settings: SettingsStore,
    pub history: SqliteHistoryStore,
    pub paused: AtomicBool,
    pub tray: Arc<TrayMenuHandles>,
    pub http_client: reqwest::Client,
    app_handle: RwLock<Option<AppHandle<Wry>>>,
    overlay: RwLock<Option<NotchOverlayHandle>>,
    signal_tx: RwLock<Option<mpsc::SyncSender<EngineSignal>>>,
    post_processor_cache: Mutex<Option<CachedPostProcessor>>,
    mic_test_slot: Mutex<Option<ActiveRecording>>,
    last_paste_target: Mutex<Option<TargetSnapshot>>,
    local_transcriber: Mutex<Option<(String, Arc<LocalTranscriber>)>>,
    active_downloads: Mutex<HashMap<String, Arc<AtomicBool>>>,
    reclaim_generation: AtomicU64,
}

impl AppRuntimeState {
    pub fn new(
        config: AppConfig,
        settings: SettingsStore,
        history: SqliteHistoryStore,
        tray: Arc<TrayMenuHandles>,
        http_client: reqwest::Client,
    ) -> Self {
        Self {
            config: RwLock::new(config),
            settings,
            history,
            paused: AtomicBool::new(false),
            tray,
            http_client,
            app_handle: RwLock::new(None),
            overlay: RwLock::new(None),
            signal_tx: RwLock::new(None),
            post_processor_cache: Mutex::new(None),
            mic_test_slot: Mutex::new(None),
            last_paste_target: Mutex::new(None),
            local_transcriber: Mutex::new(None),
            active_downloads: Mutex::new(HashMap::new()),
            reclaim_generation: AtomicU64::new(0),
        }
    }

    pub fn set_app_handle(&self, handle: AppHandle<Wry>) {
        if let Ok(mut guard) = self.app_handle.write() {
            *guard = Some(handle);
        }
    }

    pub fn app_handle(&self) -> Option<AppHandle<Wry>> {
        self.app_handle.read().ok().and_then(|guard| guard.clone())
    }

    /// Emits `yap://state-changed` ONLY when the Settings or Onboarding WebView window exists.
    pub fn emit_state_changed(&self) {
        let Some(app) = self.app_handle() else {
            return;
        };
        let settings_win = app.get_webview_window(WINDOW_SETTINGS);
        let onboarding_win = app.get_webview_window(WINDOW_ONBOARDING);
        if settings_win.is_none() && onboarding_win.is_none() {
            return;
        }
        let dto = crate::commands::build_app_state_dto(self);
        if let Some(win) = settings_win {
            let _ = win.emit("yap://state-changed", dto.clone());
        }
        if let Some(win) = onboarding_win {
            let _ = win.emit("yap://state-changed", dto);
        }
    }

    fn emit_mic_level(&self, rms: f32) {
        let Some(app) = self.app_handle() else {
            return;
        };
        let payload = MicLevelPayload { rms };
        if let Some(win) = app.get_webview_window(WINDOW_SETTINGS) {
            let _ = win.emit("yap://mic-level", payload.clone());
        }
        if let Some(win) = app.get_webview_window(WINDOW_ONBOARDING) {
            let _ = win.emit("yap://mic-level", payload);
        }
    }

    fn emit_hotkey_captured(&self, display: Option<String>, cancelled: bool) {
        let Some(app) = self.app_handle() else {
            return;
        };
        let payload = HotkeyCapturedPayload { display, cancelled };
        if let Some(win) = app.get_webview_window(WINDOW_SETTINGS) {
            let _ = win.emit("yap://hotkey-captured", payload.clone());
        }
        if let Some(win) = app.get_webview_window(WINDOW_ONBOARDING) {
            let _ = win.emit("yap://hotkey-captured", payload);
        }
    }

    /// Starts a live RAM-only microphone RMS level test (throttled ~30 fps, never saves or logs audio).
    pub fn start_mic_test(self: &Arc<Self>, device_name: Option<String>) -> Result<(), YapError> {
        self.stop_mic_test();

        let state = Arc::clone(self);
        let started = Instant::now();
        let last_emit_ms = Arc::new(AtomicU64::new(0));
        let capture_cfg = CaptureConfig::new()
            .with_device_name(device_name.filter(|s| !s.trim().is_empty()))
            .with_rms_callback(move |rms| {
                let now_ms = started.elapsed().as_millis() as u64;
                let prev = last_emit_ms.load(Ordering::Relaxed);
                if now_ms.saturating_sub(prev) >= 33
                    && last_emit_ms
                        .compare_exchange(prev, now_ms, Ordering::AcqRel, Ordering::Relaxed)
                        .is_ok()
                {
                    state.emit_mic_level(rms);
                }
            });

        let recording = AudioRecorder::new().start(capture_cfg)?;
        if let Ok(mut guard) = self.mic_test_slot.lock() {
            *guard = Some(recording);
        }
        Ok(())
    }

    /// Stops any active microphone level test and immediately zeroizes & drops its RAM buffer.
    pub fn stop_mic_test(&self) {
        if let Ok(mut guard) = self.mic_test_slot.lock() {
            if let Some(recording) = guard.take() {
                recording.cancel();
            }
        }
    }

    /// Requests the existing `WH_KEYBOARD_LL` hook loop to capture a single talk hotkey press/combo.
    pub fn begin_hotkey_capture(&self) -> Result<(), YapError> {
        let tx = self
            .signal_tx
            .read()
            .ok()
            .and_then(|guard| guard.clone())
            .ok_or_else(|| YapError::HookError("Keyboard listener is not active".into()))?;
        let (reply_tx, _reply_rx) = mpsc::channel();
        tx.try_send(EngineSignal::BeginHotkeyCapture(reply_tx))
            .map_err(|_| YapError::HookError("Keyboard event queue is busy".into()))
    }

    /// Cancels any in-progress interactive hotkey capture cleanly.
    pub fn cancel_hotkey_capture(&self) {
        if let Ok(guard) = self.signal_tx.read() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.try_send(EngineSignal::CancelHotkeyCapture);
            }
        }
    }

    pub fn record_last_paste_target(&self, snapshot: TargetSnapshot) {
        if let Ok(mut guard) = self.last_paste_target.lock() {
            *guard = Some(snapshot);
        }
    }

    /// Sends `Ctrl+Z` to undo the last dictation ONLY if the foreground window still matches
    /// the last paste target (never logs transcripts).
    pub fn undo_last_dictation(&self) -> (bool, String) {
        let target = self
            .last_paste_target
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        let Some(target) = target else {
            return (false, "Nothing to undo".into());
        };

        let current = WindowsTextInserter::new().snapshot_target();
        if current.window_handle == 0 || current.window_handle != target.window_handle {
            return (false, "Switched app — press Ctrl+Z there".into());
        }
        if current.is_password_field {
            return (false, "Password field active — undo blocked".into());
        }
        if current.is_elevated {
            return (
                false,
                "Target app is Administrator — press Ctrl+Z there".into(),
            );
        }

        if send_ctrl_z() {
            (true, "Undone".into())
        } else {
            (false, "Could not send undo — press Ctrl+Z there".into())
        }
    }

    /// Returns a shared `Arc<GroqPostProcessor>` matching the current LLM config and API key,
    /// reusing the existing instance whenever configuration is unchanged so cooldowns and
    /// `TemperatureCapabilityCache` discoveries persist across dictations.
    pub fn shared_post_processor(
        &self,
        api_key: &str,
        cfg: &AppConfig,
    ) -> Result<Arc<GroqPostProcessor>, YapError> {
        let timeout_ms = cfg.llm_timeout_secs.saturating_mul(1000);
        let fingerprint = post_processor_fingerprint(
            api_key,
            &cfg.llm_base_url,
            &cfg.llm_model,
            cfg.llm_fallback_model.as_deref(),
            timeout_ms,
        );

        if let Ok(guard) = self.post_processor_cache.lock() {
            if let Some(cached) = guard.as_ref() {
                if cached.config_fingerprint == fingerprint {
                    return Ok(Arc::clone(&cached.processor));
                }
            }
        }

        let mut llm_cfg = GroqPostProcessorConfig::new(api_key)
            .with_base_url(cfg.llm_base_url.clone())
            .with_model(cfg.llm_model.clone())
            .with_timeout_ms(timeout_ms);
        if let Some(fallback) = cfg.llm_fallback_model.clone() {
            llm_cfg = llm_cfg.with_fallback_model(fallback);
        }

        let processor = Arc::new(GroqPostProcessor::with_client(
            llm_cfg,
            self.http_client.clone(),
        )?);
        if let Ok(mut guard) = self.post_processor_cache.lock() {
            *guard = Some(CachedPostProcessor {
                config_fingerprint: fingerprint,
                processor: Arc::clone(&processor),
            });
        }
        Ok(processor)
    }

    /// Drops any cached `GroqPostProcessor` (e.g. when API key is updated or deleted) so the
    /// old zeroizing key buffer is immediately scrubbed from RAM.
    pub fn clear_post_processor_cache(&self) {
        if let Ok(mut cache) = self.post_processor_cache.lock() {
            *cache = None;
        }
    }

    pub fn set_stt_model(&self, model_id: &str) {
        let trimmed = model_id.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.config.write() {
            guard.stt_model = trimmed.to_owned();
            if let Err(err) = self.settings.save(&guard) {
                eprintln!("[yap] settings_save_error={err}");
            }
        }
        self.tray.sync_stt_model(trimmed);
        self.emit_state_changed();
        eprintln!("[yap] stt_model={trimmed}");
    }

    pub fn set_selected_microphone(&self, device_name: Option<String>) -> Result<(), YapError> {
        let normalized = device_name
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.selected_microphone = normalized;
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn set_theme(&self, theme: ThemeMode) -> Result<(), YapError> {
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.theme = theme;
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn set_indian_names_enabled(&self, enabled: bool) -> Result<(), YapError> {
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.indian_names_lexicon_enabled = enabled;
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn set_history_enabled(&self, enabled: bool) -> Result<(), YapError> {
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.history_enabled = enabled;
            self.settings.save(&guard)?;
        }
        self.history.set_enabled(enabled);
        self.emit_state_changed();
        Ok(())
    }

    pub fn set_onboarding_completed(&self, completed: bool) -> Result<(), YapError> {
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.onboarding_completed = completed;
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn set_engine_mode(
        &self,
        engine: EngineMode,
        local_model_id: Option<&str>,
    ) -> Result<(), YapError> {
        let mut model_changed = false;
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.engine = engine;
            if let Some(id) = local_model_id {
                let trimmed = id.trim();
                let next_id = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_owned())
                };
                if guard.local_model_id != next_id {
                    guard.local_model_id = next_id;
                    model_changed = true;
                }
            }
            self.settings.save(&guard)?;
        }
        if model_changed {
            self.shutdown_local_worker();
        }
        self.emit_state_changed();
        Ok(())
    }

    /// Resolves the active (or first installed) local model ID and returns a cached
    /// `LocalTranscriber` client (lazy — does NOT spawn `yap-local-stt.exe` until transcription!).
    pub fn local_transcriber_for_config(
        &self,
        cfg: &AppConfig,
    ) -> Result<(String, Arc<LocalTranscriber>), YapError> {
        let base_dir = default_models_dir()?;
        let spec = cfg
            .local_model_id
            .as_deref()
            .and_then(find_model_spec)
            .filter(|s| is_model_installed(&base_dir, s))
            .or_else(|| {
                yap_stt_local::model_catalog()
                    .iter()
                    .find(|s| is_model_installed(&base_dir, s))
            })
            .ok_or_else(|| YapError::Unsupported("No offline model installed".into()))?;

        if let Ok(guard) = self.local_transcriber.lock() {
            if let Some((cached_id, client)) = guard.as_ref() {
                if cached_id == spec.id {
                    return Ok((cached_id.clone(), Arc::clone(client)));
                }
            }
        }

        let client = Arc::new(LocalTranscriber::new(
            LocalTranscriberConfig::new(
                resolve_worker_exe_path(),
                model_install_dir(&base_dir, spec.id),
                spec.kind,
                cfg.local_idle_timeout_secs,
            )
            .with_model_id(spec.id),
        ));

        if let Ok(mut guard) = self.local_transcriber.lock() {
            if let Some((_, old)) = guard.replace((spec.id.to_owned(), Arc::clone(&client))) {
                old.shutdown_worker();
            }
        }
        Ok((spec.id.to_owned(), client))
    }

    #[must_use]
    pub fn has_any_installed_local_model(&self, cfg: &AppConfig) -> bool {
        let Ok(base_dir) = default_models_dir() else {
            return false;
        };
        if let Some(spec) = cfg.local_model_id.as_deref().and_then(find_model_spec) {
            if is_model_installed(&base_dir, spec) {
                return true;
            }
        }
        yap_stt_local::model_catalog()
            .iter()
            .any(|s| is_model_installed(&base_dir, s))
    }

    pub fn local_worker_status(&self) -> (bool, Option<String>, u64) {
        let idle_timeout_secs = self.snapshot_config().local_idle_timeout_secs;
        let Ok(guard) = self.local_transcriber.lock() else {
            return (false, None, idle_timeout_secs);
        };
        if let Some((model_id, client)) = guard.as_ref() {
            return (
                client.is_worker_running(),
                Some(model_id.clone()),
                idle_timeout_secs,
            );
        }
        (false, None, idle_timeout_secs)
    }

    pub fn shutdown_local_worker(&self) {
        if let Ok(mut guard) = self.local_transcriber.lock() {
            if let Some((_, client)) = guard.take() {
                client.shutdown_worker();
            }
        }
        self.reclaim_idle_memory();
    }

    /// Cancels any pending deferred idle RAM trim (called when recording starts or UI opens).
    pub fn cancel_scheduled_reclaim(&self) {
        self.reclaim_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Frees non-essential idle caches (exited local worker handle, SQLite page cache,
    /// lazy Indian-name phonetic heap index) and trims Windows working-set pages.
    pub fn reclaim_idle_memory(&self) {
        if let Ok(mut guard) = self.local_transcriber.lock() {
            if let Some((_, client)) = guard.as_ref() {
                if client.reap_if_exited() {
                    *guard = None;
                }
            }
        }
        self.history.shrink_memory();
        yap_core::lexicon::unload_indian_names_cache();
        clear_launchable_apps_cache();
        let _ = yap_win::trim_process_memory();
    }

    /// Schedules a single deferred idle RAM trim on Tauri's existing async runtime
    /// (zero extra OS threads). Skips trimming if another recording/UI session starts first.
    pub fn schedule_idle_memory_reclaim(self: &Arc<Self>, delay: Duration) {
        let gen = self.reclaim_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let state = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(delay).await;
            if state.reclaim_generation.load(Ordering::Acquire) != gen {
                return;
            }
            if let Some(app) = state.app_handle() {
                if app.get_webview_window(WINDOW_SETTINGS).is_some()
                    || app.get_webview_window(WINDOW_ONBOARDING).is_some()
                {
                    return;
                }
            }
            state.reclaim_idle_memory();
        });
    }

    pub fn register_download_cancel(&self, model_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.active_downloads.lock() {
            guard.insert(model_id.to_owned(), Arc::clone(&flag));
        }
        flag
    }

    pub fn clear_download_cancel(&self, model_id: &str) {
        if let Ok(mut guard) = self.active_downloads.lock() {
            guard.remove(model_id);
        }
    }

    pub fn cancel_model_download(&self, model_id: &str) -> bool {
        if let Ok(guard) = self.active_downloads.lock() {
            if let Some(flag) = guard.get(model_id) {
                flag.store(true, Ordering::Release);
                return true;
            }
        }
        false
    }

    pub fn set_display_name(&self, raw_name: Option<&str>) -> Result<(), YapError> {
        let cleaned = raw_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(48).collect::<String>());
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.display_name = cleaned;
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn add_dictionary_word(
        &self,
        term: &str,
        phonetic_hint: Option<&str>,
    ) -> Result<(), YapError> {
        let trimmed = term.trim();
        if trimmed.is_empty() {
            return Err(YapError::ConfigError(
                "Dictionary word cannot be empty".into(),
            ));
        }
        let hint = phonetic_hint
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(ToOwned::to_owned);
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            if let Some(existing) = guard
                .dictionary
                .iter_mut()
                .find(|entry| entry.term.eq_ignore_ascii_case(trimmed))
            {
                existing.term = trimmed.to_owned();
                existing.phonetic_hint = hint;
            } else {
                guard.dictionary.push(DictionaryEntry {
                    term: trimmed.to_owned(),
                    phonetic_hint: hint,
                });
            }
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn remove_dictionary_word(&self, term: &str) -> Result<bool, YapError> {
        let trimmed = term.trim();
        let removed = {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            let before = guard.dictionary.len();
            guard
                .dictionary
                .retain(|entry| !entry.term.eq_ignore_ascii_case(trimmed));
            let changed = guard.dictionary.len() != before;
            if changed {
                self.settings.save(&guard)?;
            }
            changed
        };
        if removed {
            self.emit_state_changed();
        }
        Ok(removed)
    }

    pub fn update_dictionary_word(
        &self,
        old_term: &str,
        term: &str,
        phonetic_hint: Option<&str>,
    ) -> Result<(), YapError> {
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            apply_update_dictionary_word(&mut guard.dictionary, old_term, term, phonetic_hint)?;
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn import_dictionary_words(&self, entries: &[DictionaryEntry]) -> Result<usize, YapError> {
        let changed = {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            let count = apply_import_dictionary_words(&mut guard.dictionary, entries);
            if count > 0 {
                self.settings.save(&guard)?;
            }
            count
        };
        if changed > 0 {
            self.emit_state_changed();
        }
        Ok(changed)
    }

    pub fn set_app_vibe(&self, exe: &str, vibe: VibePreset) -> Result<(), YapError> {
        let key = exe.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Err(YapError::ConfigError(
                "Executable name cannot be empty".into(),
            ));
        }
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.per_app_vibes.insert(key, vibe);
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn remove_app_vibe(&self, exe: &str) -> Result<bool, YapError> {
        let key = exe.trim().to_ascii_lowercase();
        let removed = {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            let changed = guard.per_app_vibes.remove(&key).is_some()
                || key
                    .strip_suffix(".exe")
                    .is_some_and(|stem| guard.per_app_vibes.remove(stem).is_some());
            if changed {
                self.settings.save(&guard)?;
            }
            changed
        };
        if removed {
            self.emit_state_changed();
        }
        Ok(removed)
    }

    pub fn add_or_update_snippet(
        &self,
        trigger: &str,
        replacement: &str,
        match_mode: SnippetMatchMode,
    ) -> Result<(), YapError> {
        let normalized = normalize_snippet_trigger(trigger);
        if normalized.is_empty() {
            return Err(YapError::ConfigError(
                "Snippet trigger cannot be empty".into(),
            ));
        }
        if replacement.trim().is_empty() {
            return Err(YapError::ConfigError(
                "Snippet replacement cannot be empty".into(),
            ));
        }
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            if let Some(existing) = guard
                .snippets
                .iter_mut()
                .find(|s| normalize_snippet_trigger(&s.trigger) == normalized)
            {
                existing.trigger = trigger.trim().to_owned();
                existing.replacement = replacement.to_owned();
                existing.enabled = true;
                existing.match_mode = match_mode;
            } else {
                let snippet = match match_mode {
                    SnippetMatchMode::InlinePhrase => {
                        VoiceSnippet::inline(trigger.trim(), replacement)
                    }
                    SnippetMatchMode::ExactUtterance => {
                        VoiceSnippet::new(trigger.trim(), replacement)
                    }
                };
                guard.snippets.push(snippet);
            }
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn toggle_snippet(&self, trigger: &str, enabled: bool) -> Result<bool, YapError> {
        let normalized = normalize_snippet_trigger(trigger);
        let updated = {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            let mut found = false;
            for snippet in &mut guard.snippets {
                if normalize_snippet_trigger(&snippet.trigger) == normalized {
                    snippet.enabled = enabled;
                    found = true;
                }
            }
            if found {
                self.settings.save(&guard)?;
            }
            found
        };
        if updated {
            self.emit_state_changed();
        }
        Ok(updated)
    }

    pub fn remove_snippet(&self, trigger: &str) -> Result<bool, YapError> {
        let normalized = normalize_snippet_trigger(trigger);
        let removed = {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            let before = guard.snippets.len();
            guard
                .snippets
                .retain(|s| normalize_snippet_trigger(&s.trigger) != normalized);
            let changed = guard.snippets.len() != before;
            if changed {
                self.settings.save(&guard)?;
            }
            changed
        };
        if removed {
            self.emit_state_changed();
        }
        Ok(removed)
    }

    pub fn update_snippet(
        &self,
        old_trigger: &str,
        trigger: &str,
        replacement: &str,
        match_mode: SnippetMatchMode,
    ) -> Result<(), YapError> {
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            apply_update_snippet(
                &mut guard.snippets,
                old_trigger,
                trigger,
                replacement,
                match_mode,
            )?;
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn import_snippets(
        &self,
        entries: &[(String, String, SnippetMatchMode)],
    ) -> Result<usize, YapError> {
        let changed = {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            let count = apply_import_snippets(&mut guard.snippets, entries);
            if count > 0 {
                self.settings.save(&guard)?;
            }
            count
        };
        if changed > 0 {
            self.emit_state_changed();
        }
        Ok(changed)
    }

    pub fn update_advanced_settings(
        &self,
        stt_base_url: &str,
        llm_base_url: &str,
        llm_model: &str,
        llm_fallback_model: Option<&str>,
        custom_cleanup_prompt: Option<&str>,
    ) -> Result<(), YapError> {
        let normalized_stt = normalize_base_url(stt_base_url)?;
        let normalized_llm = normalize_base_url(llm_base_url)?;
        let model = llm_model.trim();
        if model.is_empty() {
            return Err(YapError::ConfigError("LLM model ID cannot be empty".into()));
        }
        let fallback = llm_fallback_model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let custom_prompt = custom_cleanup_prompt
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            guard.stt_base_url = normalized_stt;
            guard.llm_base_url = normalized_llm;
            guard.llm_model = model.to_owned();
            guard.llm_fallback_model = fallback;
            guard.custom_cleanup_prompt = custom_prompt;
            self.settings.save(&guard)?;
        }
        if let Ok(mut cache) = self.post_processor_cache.lock() {
            *cache = None;
        }
        self.emit_state_changed();
        Ok(())
    }

    pub fn set_power_settings(
        &self,
        edit_mode: Option<bool>,
        voice_routing: Option<bool>,
        original_field: Option<bool>,
        uia_context: Option<bool>,
    ) -> Result<(), YapError> {
        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| YapError::ConfigError("Config lock poisoned".into()))?;
            apply_power_settings(
                &mut guard,
                edit_mode,
                voice_routing,
                original_field,
                uia_context,
            );
            self.settings.save(&guard)?;
        }
        self.emit_state_changed();
        Ok(())
    }

    /// Re-inserts (or copies to clipboard when focus is in Settings) a saved history entry by ID
    /// without logging transcript contents.
    pub fn paste_text_by_history_id(&self, id: i64) -> Result<(bool, String), YapError> {
        let Some(entry) = self.history.get_by_id(id)? else {
            return Ok((false, "Entry not found".into()));
        };

        let inserter = WindowsTextInserter::new();
        let snapshot = inserter.snapshot_target();

        // If the user clicked Paste Again inside Yap's own Settings window, copy cleanly to
        // clipboard so they can press Ctrl+V in their target app instead of pasting into Settings.
        let is_self_window = snapshot.process_id == std::process::id();
        if is_self_window {
            let copied = inserter.copy_to_clipboard_only(&entry.text);
            if copied.is_ok() {
                if let Some(overlay) = self.overlay_handle() {
                    overlay.show_done_with_label("Copied");
                }
                return Ok((true, "Copied to clipboard".into()));
            }
            return Ok((false, "Clipboard busy".into()));
        }

        let outcome = inserter.insert(&entry.text, &snapshot);
        eprintln!("[yap] paste_history_entry outcome={outcome:?}");
        let result = match outcome {
            InsertionOutcome::InsertedViaClipboard
            | InsertionOutcome::InsertedViaUnicodeTyping
            | InsertionOutcome::Unverified => {
                self.record_last_paste_target(snapshot);
                if let Some(overlay) = self.overlay_handle() {
                    overlay.show_done_with_label("Pasted");
                }
                (true, "Pasted".into())
            }
            InsertionOutcome::ElevatedAppCopiedToClipboard
            | InsertionOutcome::FocusChangedCopiedToClipboard => {
                if let Some(overlay) = self.overlay_handle() {
                    overlay.show_done_with_label("Copied");
                }
                (true, "Copied".into())
            }
            InsertionOutcome::BlockedPasswordField => {
                if let Some(overlay) = self.overlay_handle() {
                    overlay.show_error_with_label("Blocked");
                }
                (false, "Blocked (Password Field)".into())
            }
            InsertionOutcome::Failed(_) => {
                if let Some(overlay) = self.overlay_handle() {
                    overlay.show_error();
                }
                (false, "Insert failed".into())
            }
        };
        Ok(result)
    }

    /// Reads short single-line text from the Windows clipboard (`1..=80` chars, NEVER logged!),
    /// adds it case-insensitively to `config.dictionary`, saves `config.json`, and flashes
    /// the Dynamic Notch with `"Added"` or `"Empty"`.
    pub fn add_clipboard_word_to_dictionary(&self) {
        let raw_clip = read_clipboard_unicode_text();
        let Some(word) = raw_clip
            .as_deref()
            .and_then(sanitize_clipboard_dictionary_word)
        else {
            if let Some(overlay) = self.overlay_handle() {
                overlay.show_error_with_label("Empty");
            }
            eprintln!("[yap] dictionary_clipboard_add status=empty_or_invalid");
            return;
        };

        let mut added = false;
        let mut total_words = 0usize;
        if let Ok(mut guard) = self.config.write() {
            if !guard
                .dictionary
                .iter()
                .any(|entry| entry.term.eq_ignore_ascii_case(&word))
            {
                guard.dictionary.push(DictionaryEntry {
                    term: word,
                    phonetic_hint: None,
                });
                added = true;
                if let Err(err) = self.settings.save(&guard) {
                    eprintln!("[yap] settings_save_error={err}");
                }
            }
            total_words = guard.dictionary.len();
        }

        if let Some(overlay) = self.overlay_handle() {
            overlay.show_done_with_label("Added");
        }
        if added {
            self.emit_state_changed();
        }
        let status = if added { "added" } else { "already_present" };
        eprintln!("[yap] dictionary_clipboard_add status={status} total_words={total_words}");
    }

    /// Re-inserts the most recent saved dictation from `SqliteHistoryStore` via `WindowsTextInserter`
    /// on a short background thread so the tray UI loop never blocks (NEVER logs transcript text!).
    pub fn paste_last_dictation(self: &Arc<Self>) {
        let latest = match self.history.list_recent(1) {
            Ok(mut rows) => rows.pop(),
            Err(err) => {
                eprintln!("[yap] paste_again status=history_error error={err}");
                if let Some(overlay) = self.overlay_handle() {
                    overlay.show_error();
                }
                return;
            }
        };

        let Some(entry) = latest else {
            eprintln!("[yap] paste_again status=empty");
            if let Some(overlay) = self.overlay_handle() {
                overlay.show_error_with_label("Empty");
            }
            return;
        };

        let state = Arc::clone(self);
        let text = entry.text;
        let _ = thread::Builder::new()
            .name("yap-paste-again".into())
            .spawn(move || {
                // Brief settle so the tray context menu closes and returns focus to the target app.
                thread::sleep(Duration::from_millis(120));
                let inserter = WindowsTextInserter::new();
                let snapshot = inserter.snapshot_target();
                let outcome = inserter.insert(&text, &snapshot);
                eprintln!("[yap] paste_again outcome={outcome:?}");
                if let Some(overlay) = state.overlay_handle() {
                    match outcome {
                        InsertionOutcome::InsertedViaClipboard
                        | InsertionOutcome::InsertedViaUnicodeTyping
                        | InsertionOutcome::Unverified => {
                            state.record_last_paste_target(snapshot);
                            overlay.show_done_with_label("Pasted");
                        }
                        InsertionOutcome::ElevatedAppCopiedToClipboard
                        | InsertionOutcome::FocusChangedCopiedToClipboard => {
                            overlay.show_done_with_label("Copied");
                        }
                        InsertionOutcome::BlockedPasswordField => {
                            overlay.show_error_with_label("Blocked");
                        }
                        InsertionOutcome::Failed(_) => {
                            overlay.show_error();
                        }
                    }
                }
            });
    }

    pub fn overlay_handle(&self) -> Option<NotchOverlayHandle> {
        self.overlay.read().ok().and_then(|guard| guard.clone())
    }

    pub fn set_overlay_style(&self, style: OverlayStyle) {
        if let Ok(mut guard) = self.config.write() {
            guard.overlay_style = style;
            if let Err(err) = self.settings.save(&guard) {
                eprintln!("[yap] settings_save_error={err}");
            }
        }
        self.tray.sync_overlay_style(style);
        if let Some(overlay) = self.overlay_handle() {
            overlay.set_style(style);
        }
        self.emit_state_changed();
        eprintln!("[yap] overlay_style={style:?}");
    }

    pub fn preview_notch(&self) {
        if let Some(overlay) = self.overlay_handle() {
            overlay.preview_demo();
        }
    }

    pub fn snapshot_config(&self) -> AppConfig {
        self.config
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Updates the configured hold hotkey, persists `config.json`, updates tray radio items,
    /// and reloads the live dictation engine immediately without restarting.
    pub fn set_hold_shortcut(&self, binding: ShortcutBinding) {
        let display = binding.display_name();
        if let Ok(mut guard) = self.config.write() {
            guard.hold_shortcut = binding.clone();
            if let Err(err) = self.settings.save(&guard) {
                eprintln!("[yap] settings_save_error={err}");
            }
        }
        self.tray.sync_hotkey(&binding);
        if let Ok(guard) = self.signal_tx.read() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.try_send(EngineSignal::ReloadShortcuts);
            }
        }
        self.emit_state_changed();
        eprintln!("[yap] hotkey=\"{display}\"");
    }

    pub fn set_vibe(&self, vibe: VibePreset) {
        if let Ok(mut guard) = self.config.write() {
            guard.vibe = vibe;
            if let Err(err) = self.settings.save(&guard) {
                eprintln!("[yap] settings_save_error={err}");
            }
        }
        self.tray.sync_vibe(vibe);
        self.emit_state_changed();
    }

    pub fn set_language(&self, language: LanguageMode) {
        if let Ok(mut guard) = self.config.write() {
            guard.language = language;
            if let Err(err) = self.settings.save(&guard) {
                eprintln!("[yap] settings_save_error={err}");
            }
        }
        self.tray.sync_language(language);
        self.emit_state_changed();
    }

    pub fn toggle_paused(&self) -> bool {
        let now_paused = !self.paused.load(Ordering::Acquire);
        self.paused.store(now_paused, Ordering::Release);
        self.tray.set_paused(now_paused);
        self.emit_state_changed();
        now_paused
    }
}

enum EngineSignal {
    Key(KeyHookEvent),
    Power(PowerEvent),
    ReloadShortcuts,
    BeginHotkeyCapture(mpsc::Sender<Option<ShortcutBinding>>),
    CancelHotkeyCapture,
    Shutdown,
}

/// Active background handle owning the Win32 keyboard hook, power monitor,
/// native Dynamic Notch overlay, and coordinator thread.
pub struct DictationEngine {
    signal_tx: mpsc::SyncSender<EngineSignal>,
    _hook: KeyboardHook,
    _power: PowerMonitor,
    _overlay: Option<NotchOverlay>,
    coordinator: Option<JoinHandle<()>>,
    _runtime: Arc<Runtime>,
}

impl DictationEngine {
    /// Starts the low-level keyboard hook, power monitor, native Dynamic Notch overlay,
    /// and zero-polling dictation loop.
    pub fn start(state: Arc<AppRuntimeState>) -> Result<Self, YapError> {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("yap-tokio")
                .enable_all()
                .build()
                .map_err(|e| YapError::ConfigError(format!("Tokio runtime init failed: {e}")))?,
        );

        let initial_style = state.snapshot_config().overlay_style;
        let overlay = match NotchOverlay::start(initial_style) {
            Ok((overlay, handle)) => {
                if let Ok(mut guard) = state.overlay.write() {
                    *guard = Some(handle);
                }
                Some(overlay)
            }
            Err(err) => {
                eprintln!("[yap] overlay_init_warning={err}");
                None
            }
        };

        let (hook, key_rx) = KeyboardHook::start_default()?;
        let (power, power_rx) = PowerMonitor::start_default()?;
        let (signal_tx, signal_rx) = mpsc::sync_channel::<EngineSignal>(256);

        if let Ok(mut guard) = state.signal_tx.write() {
            *guard = Some(signal_tx.clone());
        }

        // Forward keyboard hook events (blocking recv => 0% idle CPU).
        let key_tx = signal_tx.clone();
        thread::Builder::new()
            .name("yap-key-fwd".into())
            .spawn(move || {
                while let Ok(ev) = key_rx.recv() {
                    if key_tx.try_send(EngineSignal::Key(ev)).is_err() {
                        // Never block hook forwarding if channel is full or closed.
                    }
                }
            })
            .map_err(|e| YapError::HookError(format!("Key forwarder spawn failed: {e}")))?;

        // Forward power events (blocking recv => 0% idle CPU).
        let pwr_tx = signal_tx.clone();
        thread::Builder::new()
            .name("yap-pwr-fwd".into())
            .spawn(move || {
                while let Ok(ev) = power_rx.recv() {
                    let _ = pwr_tx.try_send(EngineSignal::Power(ev));
                }
            })
            .map_err(|e| YapError::HookError(format!("Power forwarder spawn failed: {e}")))?;

        let rt_clone = Arc::clone(&runtime);
        let coordinator = thread::Builder::new()
            .name("yap-pipeline".into())
            .spawn(move || run_coordinator_loop(signal_rx, state, rt_clone))
            .map_err(|e| YapError::HookError(format!("Pipeline thread spawn failed: {e}")))?;

        Ok(Self {
            signal_tx,
            _hook: hook,
            _power: power,
            _overlay: overlay,
            coordinator: Some(coordinator),
            _runtime: runtime,
        })
    }
}

impl Drop for DictationEngine {
    fn drop(&mut self) {
        let _ = self.signal_tx.try_send(EngineSignal::Shutdown);
        if let Some(handle) = self.coordinator.take() {
            let _ = handle.join();
        }
    }
}

/// Converts a `yap_win::KeyHookEvent` into a `yap_core::shortcut::ShortcutInputEvent`.
#[must_use]
pub fn map_hook_event(
    event: KeyHookEvent,
    matcher_state: &ShortcutInputState,
) -> ShortcutInputEvent {
    match event.key {
        MappedKey::Modifier(modifier) => ShortcutInputEvent::ModifierChanged {
            key_code: modifier_to_vk(modifier),
            is_down: event.is_down,
        },
        MappedKey::Escape => {
            let is_repeat = event.is_down && matcher_state.pressed_key_codes.contains(&VK_ESCAPE);
            ShortcutInputEvent::KeyChanged {
                key_code: VK_ESCAPE,
                is_down: event.is_down,
                is_repeat,
            }
        }
        MappedKey::Other(vk) => {
            let key_code = u16::try_from(vk).unwrap_or(0);
            let is_repeat = event.is_down && matcher_state.pressed_key_codes.contains(&key_code);
            ShortcutInputEvent::KeyChanged {
                key_code,
                is_down: event.is_down,
                is_repeat,
            }
        }
    }
}

pub const fn modifier_to_vk(modifier: ModifierKey) -> u16 {
    match modifier {
        ModifierKey::Control(ModifierSide::Left) => VK_LCONTROL,
        ModifierKey::Control(ModifierSide::Right) => VK_RCONTROL,
        ModifierKey::Alt(ModifierSide::Left) => VK_LMENU,
        ModifierKey::Alt(ModifierSide::Right) => VK_RMENU,
        ModifierKey::Shift(ModifierSide::Left) => VK_LSHIFT,
        ModifierKey::Shift(ModifierSide::Right) => VK_RSHIFT,
        ModifierKey::Win(ModifierSide::Left) => VK_LWIN,
        ModifierKey::Win(ModifierSide::Right) => VK_RWIN,
    }
}

/// Interactive step result produced by `HotkeyRecorder` during `--record-hotkey`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyRecordStep {
    /// Still waiting for the user to finish pressing a key or releasing a standalone modifier.
    Pending,
    /// User pressed `Esc` to cancel interactive recording.
    Cancelled,
    /// Captured a valid talk hotkey binding.
    Captured(ShortcutBinding),
}

/// Pure state machine for interactive `--record-hotkey` capture.
///
/// - Pressing a non-modifier key (standalone like `F5` or combo like `Ctrl+Space` / `Win+Shift+F23`)
///   captures immediately on key-down.
/// - Pressing a modifier-only key (like `Right Alt` or `Right Shift`) captures cleanly on release
///   when no non-modifier key was pressed in between.
/// - Pressing `Esc` cancels immediately.
#[derive(Debug, Default)]
pub struct HotkeyRecorder {
    pressed_modifiers: BTreeSet<u16>,
    peak_modifiers: BTreeSet<u16>,
    last_modifier_down: Option<u16>,
}

impl HotkeyRecorder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, event: KeyHookEvent) -> HotkeyRecordStep {
        match event.key {
            MappedKey::Escape => {
                if event.is_down {
                    HotkeyRecordStep::Cancelled
                } else {
                    HotkeyRecordStep::Pending
                }
            }
            MappedKey::Modifier(modifier) => {
                let vk = modifier_to_vk(modifier);
                if event.is_down {
                    self.pressed_modifiers.insert(vk);
                    self.peak_modifiers.insert(vk);
                    self.last_modifier_down = Some(vk);
                    HotkeyRecordStep::Pending
                } else {
                    self.pressed_modifiers.remove(&vk);
                    if self.pressed_modifiers.is_empty() {
                        if let Some(primary_vk) = self.last_modifier_down.take() {
                            let other_mods: BTreeSet<u16> = self
                                .peak_modifiers
                                .iter()
                                .copied()
                                .filter(|&c| c != primary_vk)
                                .collect();
                            self.peak_modifiers.clear();
                            let binding = if other_mods.is_empty() {
                                ShortcutBinding::from_recorded_key(
                                    primary_vk,
                                    ShortcutModifiers::EMPTY,
                                    None,
                                )
                            } else {
                                let logical = ShortcutBinding::modifiers_for(&other_mods);
                                ShortcutBinding::from_recorded_key(
                                    primary_vk,
                                    logical,
                                    Some(other_mods),
                                )
                            };
                            return HotkeyRecordStep::Captured(binding);
                        }
                        self.peak_modifiers.clear();
                    }
                    HotkeyRecordStep::Pending
                }
            }
            MappedKey::Other(raw_vk) => {
                if !event.is_down {
                    return HotkeyRecordStep::Pending;
                }
                let Ok(vk) = u16::try_from(raw_vk) else {
                    return HotkeyRecordStep::Pending;
                };
                if vk == 0 {
                    return HotkeyRecordStep::Pending;
                }
                let logical = ShortcutBinding::modifiers_for(&self.pressed_modifiers);
                self.pressed_modifiers.clear();
                self.peak_modifiers.clear();
                self.last_modifier_down = None;
                HotkeyRecordStep::Captured(ShortcutBinding::from_recorded_key(vk, logical, None))
            }
        }
    }
}

/// Checks whether the current process is running elevated (Administrator) on Windows.
///
/// Yap never requests UAC elevation; this helper is used only to emit a helpful startup hint
/// if the user accidentally launched `yap.exe` from an elevated terminal.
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
        // SAFETY: Standard Win32 read-only token elevation query on the current process handle.
        let opened =
            unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token_handle) };
        if opened == 0 || token_handle == 0 {
            return false;
        }

        let mut elevation: u32 = 0;
        let mut return_len: u32 = 0;
        // SAFETY: `elevation` is a 4-byte `TOKEN_ELEVATION` DWORD matching `TOKEN_ELEVATION_CLASS`.
        let ok = unsafe {
            GetTokenInformation(
                token_handle,
                TOKEN_ELEVATION_CLASS,
                &mut elevation,
                std::mem::size_of::<u32>() as u32,
                &mut return_len,
            )
        };
        // SAFETY: Valid handle returned by `OpenProcessToken`.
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

struct ActiveSession {
    recording: ActiveRecording,
    target_snapshot: TargetSnapshot,
    uia_probe: Option<tokio::task::JoinHandle<UiaSessionProbe>>,
}

fn run_coordinator_loop(
    signal_rx: mpsc::Receiver<EngineSignal>,
    state: Arc<AppRuntimeState>,
    runtime: Arc<Runtime>,
) {
    let mut shortcut_config = state.snapshot_config().shortcut_configuration();
    let mut matcher_state = ShortcutInputState::default();
    let mut controller = DictationShortcutSessionController::new();
    let mut active_session: Option<ActiveSession> = None;
    let mut active_hotkey_capture: Option<(HotkeyRecorder, mpsc::Sender<Option<ShortcutBinding>>)> =
        None;
    let mut double_tap_deadline: Option<Instant> = None;
    let is_transcribing = Arc::new(AtomicBool::new(false));
    let mut active_cancel_tx: Option<watch::Sender<bool>> = None;
    let started_epoch = Instant::now();
    let recorder = AudioRecorder::new();

    loop {
        let next_signal = match double_tap_deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match signal_rx.recv_timeout(remaining) {
                    Ok(sig) => Some(sig),
                    Err(RecvTimeoutError::Timeout) => {
                        double_tap_deadline = None;
                        if let Some(DictationShortcutAction::Stop) =
                            controller.handle_double_tap_timeout()
                        {
                            finish_and_transcribe(
                                active_session.take(),
                                &state,
                                &runtime,
                                &is_transcribing,
                                &mut active_cancel_tx,
                            );
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            None => match signal_rx.recv() {
                Ok(sig) => Some(sig),
                Err(_) => break,
            },
        };

        let Some(signal) = next_signal else {
            continue;
        };

        match signal {
            EngineSignal::Shutdown => {
                if let Some(session) = active_session.take() {
                    session.recording.cancel();
                }
                if let Some(cancel_tx) = active_cancel_tx.take() {
                    let _ = cancel_tx.send(true);
                }
                break;
            }
            EngineSignal::BeginHotkeyCapture(reply_tx) => {
                double_tap_deadline = None;
                if let Some(session) = active_session.take() {
                    session.recording.cancel();
                    if let Some(overlay) = state.overlay_handle() {
                        overlay.hide();
                    }
                    state.tray.set_status("Ready");
                }
                controller.reset();
                matcher_state = ShortcutInputState::default();
                if let Some((_, prev_tx)) = active_hotkey_capture.take() {
                    let _ = prev_tx.send(None);
                }
                active_hotkey_capture = Some((HotkeyRecorder::new(), reply_tx));
            }
            EngineSignal::CancelHotkeyCapture => {
                if let Some((_, reply_tx)) = active_hotkey_capture.take() {
                    let _ = reply_tx.send(None);
                    state.emit_hotkey_captured(None, true);
                }
                matcher_state = ShortcutInputState::default();
            }
            EngineSignal::ReloadShortcuts => {
                let updated = state.snapshot_config().shortcut_configuration();
                if updated != shortcut_config {
                    shortcut_config = updated;
                    matcher_state = ShortcutInputState::default();
                    double_tap_deadline = None;
                    if let Some(session) = active_session.take() {
                        session.recording.cancel();
                        if let Some(overlay) = state.overlay_handle() {
                            overlay.hide();
                        }
                        state.tray.set_status("Ready");
                    }
                    controller.reset();
                }
            }
            EngineSignal::Power(power_ev) => {
                eprintln!("[yap] power_event={power_ev:?}");
                let reduced = ShortcutMatcher::reduce(
                    matcher_state,
                    ShortcutInputEvent::BackendReset,
                    &shortcut_config,
                );
                matcher_state = reduced.state;
                double_tap_deadline = None;
                if let Some(session) = active_session.take() {
                    session.recording.cancel();
                    if let Some(overlay) = state.overlay_handle() {
                        overlay.hide();
                    }
                    controller.reset();
                    state.tray.set_status("Ready");
                }
            }
            EngineSignal::Key(key_ev) => {
                if let Some((mut recorder_sm, reply_tx)) = active_hotkey_capture.take() {
                    match recorder_sm.feed(key_ev) {
                        HotkeyRecordStep::Pending => {
                            active_hotkey_capture = Some((recorder_sm, reply_tx));
                        }
                        HotkeyRecordStep::Cancelled => {
                            let _ = reply_tx.send(None);
                            state.emit_hotkey_captured(None, true);
                            matcher_state = ShortcutInputState::default();
                        }
                        HotkeyRecordStep::Captured(binding) => {
                            let display = binding.display_name();
                            state.set_hold_shortcut(binding.clone());
                            shortcut_config = state.snapshot_config().shortcut_configuration();
                            matcher_state = ShortcutInputState::default();
                            controller.reset();
                            let _ = reply_tx.send(Some(binding));
                            state.emit_hotkey_captured(Some(display), false);
                        }
                    }
                    continue;
                }

                let input_ev = map_hook_event(key_ev, &matcher_state);
                let reduced = ShortcutMatcher::reduce(matcher_state, input_ev, &shortcut_config);
                matcher_state = reduced.state;

                if state.paused.load(Ordering::Acquire) {
                    continue;
                }

                let now_secs = started_epoch.elapsed().as_secs_f64();
                for sc_ev in reduced.emitted_events {
                    let busy = is_transcribing.load(Ordering::Acquire);
                    let Some(action) = controller.handle(sc_ev, busy, true, now_secs) else {
                        continue;
                    };

                    match action {
                        DictationShortcutAction::Start(_) => {
                            double_tap_deadline = None;
                            state.cancel_scheduled_reclaim();
                            let inserter = WindowsTextInserter::new();
                            let snapshot = inserter.snapshot_target_fast();
                            let cfg = state.snapshot_config();

                            if snapshot.is_password_field {
                                eprintln!("[yap] state=blocked_password_field");
                                controller.reset();
                                if let Some(overlay) = state.overlay_handle() {
                                    overlay.show_error_with_label("Blocked");
                                }
                                state.tray.set_status("Blocked (Password Field)");
                                continue;
                            }

                            // Show Dynamic Notch BEFORE opening WASAPI so visual feedback appears
                            // in < 15 ms even on cold mic wake (100% silent).
                            if let Some(overlay) = state.overlay_handle() {
                                overlay.show_listening(false);
                            }

                            let mut capture_cfg = CaptureConfig::new()
                                .with_device_name(cfg.selected_microphone.clone());
                            if let Some(overlay_for_rms) = state.overlay_handle() {
                                capture_cfg = capture_cfg.with_rms_callback(move |rms| {
                                    overlay_for_rms.push_rms(rms);
                                });
                            }

                            match recorder.start(capture_cfg) {
                                Ok(recording) => {
                                    eprintln!(
                                        "[yap] state=recording open_latency_ms={} device_select_ms={} resampler_init_ms={} stream_start_ms={} device_rate_hz={} channels={}",
                                        recording.open_latency_ms(),
                                        recording.device_select_ms(),
                                        recording.resampler_init_ms(),
                                        recording.stream_start_ms(),
                                        recording.device_sample_rate_hz(),
                                        recording.device_channels()
                                    );
                                    state.tray.set_status("Recording");
                                    let want_selection =
                                        should_capture_selected_text(&snapshot, &cfg);
                                    let want_context = should_capture_uia_context(&snapshot, &cfg);
                                    let uia_probe =
                                        if !snapshot.is_elevated && snapshot.window_handle != 0 {
                                            let snap_for_probe = snapshot.clone();
                                            Some(runtime.spawn_blocking(move || {
                                                probe_focused_uia_session(
                                                    &snap_for_probe,
                                                    want_selection,
                                                    want_context,
                                                )
                                            }))
                                        } else {
                                            None
                                        };
                                    active_session = Some(ActiveSession {
                                        recording,
                                        target_snapshot: snapshot,
                                        uia_probe,
                                    });
                                }
                                Err(err) => {
                                    eprintln!("[yap] state=record_start_error error={err}");
                                    controller.reset();
                                    if let Some(overlay) = state.overlay_handle() {
                                        let label = match err {
                                            YapError::MicrophoneNotFound
                                            | YapError::MicrophonePermissionDenied
                                            | YapError::MicrophoneDisconnected => "No Mic",
                                            _ => "Mic Error",
                                        };
                                        overlay.show_error_with_label(label);
                                    }
                                    state.tray.set_status("Mic Error");
                                }
                            }
                        }
                        DictationShortcutAction::SwitchedToToggle => {
                            double_tap_deadline = None;
                            eprintln!("[yap] state=recording_locked");
                            if let Some(overlay) = state.overlay_handle() {
                                overlay.show_listening(true);
                            }
                            state.tray.set_status("Recording (Locked)");
                        }
                        DictationShortcutAction::AwaitDoubleTap(window_secs) => {
                            double_tap_deadline =
                                Some(Instant::now() + Duration::from_secs_f64(window_secs));
                        }
                        DictationShortcutAction::Cancel => {
                            double_tap_deadline = None;
                            if let Some(session) = active_session.take() {
                                session.recording.cancel();
                            }
                            if let Some(cancel_tx) = active_cancel_tx.take() {
                                let _ = cancel_tx.send(true);
                            }
                            if let Some(overlay) = state.overlay_handle() {
                                overlay.hide();
                            }
                            eprintln!("[yap] state=cancelled");
                            state.tray.set_status("Ready");
                        }
                        DictationShortcutAction::Stop => {
                            double_tap_deadline = None;
                            finish_and_transcribe(
                                active_session.take(),
                                &state,
                                &runtime,
                                &is_transcribing,
                                &mut active_cancel_tx,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn finish_and_transcribe(
    session: Option<ActiveSession>,
    state: &Arc<AppRuntimeState>,
    runtime: &Arc<Runtime>,
    is_transcribing: &Arc<AtomicBool>,
    active_cancel_tx: &mut Option<watch::Sender<bool>>,
) {
    let Some(session) = session else {
        if let Some(overlay) = state.overlay_handle() {
            overlay.hide();
        }
        state.tray.set_status("Ready");
        return;
    };

    let release_instant = Instant::now();
    let capture_output = match session.recording.stop() {
        Ok(out) => out,
        Err(err) => {
            eprintln!("[yap] state=record_stop_error error={err}");
            if let Some(overlay) = state.overlay_handle() {
                overlay.show_error();
            }
            state.tray.set_status("Ready");
            return;
        }
    };

    if capture_output.audio.is_empty() || capture_output.audio.duration_ms < 120 {
        let skipped_duration_ms = capture_output.audio.duration_ms;
        let device_rate_hz = capture_output.timing.device_sample_rate_hz;
        let xrun_count = capture_output.timing.xrun_count;
        // Drop and zeroize audio immediately on short accidental taps.
        drop(capture_output);
        if let Some(overlay) = state.overlay_handle() {
            overlay.hide();
        }
        eprintln!(
            "[yap] state=skipped_short_clip duration_ms={skipped_duration_ms} device_rate_hz={device_rate_hz} xrun_count={xrun_count}"
        );
        state.tray.set_status("Ready");
        return;
    }

    if let Some(overlay) = state.overlay_handle() {
        overlay.show_thinking();
    }

    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    *active_cancel_tx = Some(cancel_tx);
    is_transcribing.store(true, Ordering::Release);
    state.tray.set_status("Transcribing");

    let state_clone = Arc::clone(state);
    let busy_flag = Arc::clone(is_transcribing);
    let snapshot = session.target_snapshot;
    let uia_probe = session.uia_probe;
    let audio = capture_output.audio;
    let capture_timing = capture_output.timing;

    runtime.spawn(async move {
        let duration_ms = audio.duration_ms;
        let cfg = state_clone.snapshot_config();

        let uia_started = Instant::now();
        let probe = match uia_probe {
            Some(handle) => {
                tokio::time::timeout(Duration::from_millis(200), handle)
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            }
            None => UiaSessionProbe::default(),
        };
        let uia_ms = uia_started.elapsed().as_millis() as u64;

        if probe.is_password_field {
            drop(audio);
            eprintln!("[yap] state=blocked_password_field_uia uia_ms={uia_ms}");
            if let Some(overlay) = state_clone.overlay_handle() {
                overlay.show_error_with_label("Blocked");
            }
            state_clone.tray.set_status("Blocked (Password Field)");
            busy_flag.store(false, Ordering::Release);
            state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
            return;
        }

        let selected_text = probe.selected_text;
        let context_summary = probe.context_summary;

        let stt_req = TranscriptionRequest {
            model: cfg.stt_model.clone(),
            language: cfg.language,
            language_hint: cfg.language.stt_language_hint().map(ToOwned::to_owned),
            prompt_hint: build_stt_prompt(cfg.language, &cfg.dictionary),
            timeout_ms: cfg.stt_timeout_secs.saturating_mul(1000),
        };

        let mut used_local_stt = false;
        let mut api_key = None;

        let stt_res = if cfg.engine == EngineMode::Local {
            used_local_stt = true;
            state_clone.tray.set_status("Transcribing (Offline)");
            match state_clone.local_transcriber_for_config(&cfg) {
                Ok((_, local)) => local.transcribe(&audio, &stt_req).await,
                Err(err) => Err(err),
            }
        } else {
            let secret_store = WindowsSecretStore::new();
            let loaded_key = match secret_store.get_secret(GROQ_API_KEY_SECRET_NAME) {
                Ok(Some(key)) if !key.trim().is_empty() => Ok(key),
                Ok(_) => Err(YapError::MissingApiKey),
                Err(err) => Err(err),
            };

            let cloud_res = match loaded_key {
                Ok(key) => {
                    let stt_cfg = GroqTranscriberConfig::new(key.as_str())
                        .with_base_url(cfg.stt_base_url.clone())
                        .with_timeout_ms(cfg.stt_timeout_secs.saturating_mul(1000));
                    match GroqTranscriber::with_client(stt_cfg, state_clone.http_client.clone()) {
                        Ok(transcriber) => {
                            let res = transcriber
                                .transcribe_with_cancel(&audio, &stt_req, &mut cancel_rx)
                                .await;
                            if res.is_ok() {
                                api_key = Some(key);
                            }
                            res
                        }
                        Err(err) => Err(err),
                    }
                }
                Err(err) => Err(err),
            };

            match cloud_res {
                Ok(ok) => Ok(ok),
                Err(cloud_err)
                    if should_fallback_to_local(
                        cfg.engine,
                        &cloud_err,
                        state_clone.has_any_installed_local_model(&cfg),
                    ) =>
                {
                    used_local_stt = true;
                    eprintln!("[yap] state=auto_fallback_to_local reason={cloud_err}");
                    state_clone.tray.set_status("Offline Fallback");
                    match state_clone.local_transcriber_for_config(&cfg) {
                        Ok((_, local)) => local.transcribe(&audio, &stt_req).await,
                        Err(err) => Err(err),
                    }
                }
                Err(err) => Err(err),
            }
        };

        // Immediately zeroize and drop audio from RAM as soon as STT returns.
        drop(audio);

        let stt_res = match stt_res {
            Ok(res) => res,
            Err(YapError::Cancelled) => {
                eprintln!("[yap] state=cancelled_during_stt");
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.hide();
                }
                state_clone.tray.set_status("Ready");
                busy_flag.store(false, Ordering::Release);
                return;
            }
            Err(YapError::MissingApiKey) => {
                eprintln!("[yap] state=error reason=missing_api_key");
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_error_with_label("No Key");
                }
                state_clone.tray.set_status("Missing API Key");
                busy_flag.store(false, Ordering::Release);
                return;
            }
            Err(YapError::Unsupported(_)) if used_local_stt => {
                eprintln!("[yap] state=error reason=no_local_model");
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_error_with_label("No Model");
                }
                state_clone.tray.set_status("No Offline Model");
                busy_flag.store(false, Ordering::Release);
                return;
            }
            Err(err) => {
                let _friendly = TranscriptionErrorPresentation::message_for_error(&err, true);
                eprintln!("[yap] state=stt_error offline={used_local_stt} error={err}");
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_error();
                }
                state_clone.tray.set_status("STT Error");
                busy_flag.store(false, Ordering::Release);
                return;
            }
        };

        if stt_res.filtered_as_hallucination || stt_res.text.trim().is_empty() {
            eprintln!(
                "[yap] state=empty_or_filtered stt_ms={} filtered={}",
                stt_res.latency_ms, stt_res.filtered_as_hallucination
            );
            if let Some(overlay) = state_clone.overlay_handle() {
                overlay.hide();
            }
            state_clone.tray.set_status("Ready");
            busy_flag.store(false, Ordering::Release);
            return;
        }

        let parsed_cmd = parse_transcript_commands(&stt_res.text, true);
        let raw_text = parsed_cmd.transcript;
        if raw_text.is_empty() {
            if let Some(overlay) = state_clone.overlay_handle() {
                overlay.hide();
            }
            state_clone.tray.set_status("Ready");
            busy_flag.store(false, Ordering::Release);
            return;
        }

        // Apply voice snippets immediately after STT (never logs snippet payloads or transcripts).
        let (candidate_text, exact_snippet_match) =
            resolve_snippet_before_cleanup(&raw_text, &cfg.snippets);

        let active_context_summary = if cfg.uia_context_enabled {
            context_summary
        } else {
            None
        };

        let mut insert_snapshot = snapshot.clone();
        let mut insert_original_field_enabled = cfg.original_field_insertion_enabled;
        let mut use_voice_routed_insert = false;
        let mut force_clipboard_copy = false;
        let mut skip_trailing_space = exact_snippet_match;
        let mut effective_vibe = cfg.effective_vibe_for_app(snapshot.process_name.as_deref());
        let mut route_ms = 0u64;

        let (final_text, cleanup_latency_ms) = if let (Some(sel), Some(key_ref)) = (
            if cfg.edit_mode_enabled && !exact_snippet_match {
                selected_text.as_ref()
            } else {
                None
            },
            api_key.as_ref(),
        ) {
            // Phase 6 Edit Mode: rewrite highlighted text with spoken instruction.
            // Never log selected text, spoken instruction, context summary, or LLM output.
            state_clone.tray.set_status("Editing");
            let edit_req = EditModeRequest {
                selected_text: sel.as_str().to_owned(),
                spoken_instruction: raw_text.clone(),
                vibe: effective_vibe,
                language: cfg.language,
                output_language: cfg.output_language.clone(),
                dictionary: build_cleanup_dictionary(&raw_text, &cfg),
                context_summary: active_context_summary.clone(),
                model: cfg.llm_model.clone(),
                fallback_model: cfg.llm_fallback_model.clone(),
                timeout_ms: cfg.llm_timeout_secs.saturating_mul(1000),
            };
            let edit_result = match state_clone.shared_post_processor(key_ref.as_str(), &cfg) {
                Ok(processor) => processor.transform_selection(&edit_req).await,
                Err(err) => Err(err),
            };
            drop(selected_text);
            drop(api_key);

            match edit_result {
                Ok(edited) if !edited.text.trim().is_empty() => {
                    skip_trailing_space = true;
                    eprintln!("[yap] state=edit_mode_ok edit_ms={}", edited.latency_ms);
                    (edited.text, Some(edited.latency_ms))
                }
                Ok(_) => {
                    eprintln!("[yap] state=edit_mode_failed reason=empty_output");
                    if let Some(overlay) = state_clone.overlay_handle() {
                        overlay.show_error_with_label("Edit Failed");
                    }
                    state_clone.tray.set_status("Edit Failed");
                    busy_flag.store(false, Ordering::Release);
                    state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
                    return;
                }
                Err(err) => {
                    eprintln!("[yap] state=edit_mode_failed error={err}");
                    if let Some(overlay) = state_clone.overlay_handle() {
                        overlay.show_error_with_label("Edit Failed");
                    }
                    state_clone.tray.set_status("Edit Failed");
                    busy_flag.store(false, Ordering::Release);
                    state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
                    return;
                }
            }
        } else {
            drop(selected_text);

            let mut text_for_cleanup = candidate_text;
            let mut cleanup_context = active_context_summary;
            let mut bypass_cleanup = false;
            let mut pending_activate_app: Option<yap_core::routing::VoiceRouteApp> = None;
            let mut pending_launch_app: Option<yap_core::routing::LaunchableApp> = None;

            // Phase 6 Voice Routing & App/File Launcher:
            // "type in Terminal, ..." (even if closed), "search ... on Google", "open Chrome/Downloads/notes.txt".
            if !exact_snippet_match && cfg.voice_routing_enabled {
                let has_route_candidates = !VoiceRouting::candidates(&raw_text).is_empty();
                let launch_cmd = VoiceRouting::parse_launch_command(&raw_text);
                if has_route_candidates || launch_cmd.is_some() {
                    let route_started = Instant::now();
                    let (running_apps, installed_apps) = tokio::task::spawn_blocking(|| {
                        (list_running_route_apps(), list_launchable_apps())
                    })
                    .await
                    .unwrap_or_default();

                    if has_route_candidates {
                        if let Some(route) =
                            VoiceRouting::route_or_launch(&raw_text, &running_apps, &installed_apps)
                        {
                            match route.destination {
                                VoiceRouteDestination::GoogleSearch => {
                                    drop(api_key);
                                    if *cancel_rx.borrow() {
                                        eprintln!("[yap] state=cancelled_before_route");
                                        if let Some(overlay) = state_clone.overlay_handle() {
                                            overlay.hide();
                                        }
                                        state_clone.tray.set_status("Ready");
                                        busy_flag.store(false, Ordering::Release);
                                        return;
                                    }
                                    let query = route.text;
                                    let search_res = tokio::task::spawn_blocking(move || {
                                        open_google_search(&query)
                                    })
                                    .await
                                    .unwrap_or_else(|e| {
                                        Err(YapError::InsertionError(format!(
                                            "Google search task join failed: {e}"
                                        )))
                                    });
                                    match search_res {
                                        Ok(()) => {
                                            eprintln!(
                                                "[yap] state=voice_route destination=google_search duration_ms={duration_ms} stt_ms={} route_ms={}",
                                                stt_res.latency_ms,
                                                route_started.elapsed().as_millis()
                                            );
                                            if let Some(overlay) = state_clone.overlay_handle() {
                                                overlay.show_done_with_label("Searched");
                                            }
                                            state_clone.tray.set_status("Ready");
                                        }
                                        Err(err) => {
                                            eprintln!(
                                                "[yap] state=voice_route_error destination=google_search error={err}"
                                            );
                                            if let Some(overlay) = state_clone.overlay_handle() {
                                                overlay.show_error_with_label("Search Failed");
                                            }
                                            state_clone.tray.set_status("Search Failed");
                                        }
                                    }
                                    busy_flag.store(false, Ordering::Release);
                                    state_clone
                                        .schedule_idle_memory_reclaim(Duration::from_secs(60));
                                    return;
                                }
                                VoiceRouteDestination::App(target_app) => {
                                    let target_proc = target_app.process_name.clone();
                                    insert_original_field_enabled = false;
                                    cleanup_context = None;
                                    effective_vibe = cfg.effective_vibe_for_app(Some(&target_proc));
                                    text_for_cleanup = route.text;
                                    if VoiceRouting::is_terminal(&target_proc) {
                                        bypass_cleanup = true;
                                        skip_trailing_space = true;
                                    }
                                    pending_activate_app = Some(target_app);
                                }
                                VoiceRouteDestination::LaunchApp(closed_app) => {
                                    let expected_proc = closed_app.process_name.clone();
                                    insert_original_field_enabled = false;
                                    cleanup_context = None;
                                    effective_vibe =
                                        cfg.effective_vibe_for_app(Some(&expected_proc));
                                    text_for_cleanup = route.text;
                                    if VoiceRouting::is_terminal(&expected_proc) {
                                        bypass_cleanup = true;
                                        skip_trailing_space = true;
                                    }
                                    pending_launch_app = Some(closed_app);
                                }
                            }
                        } else if let Some(cmd) = launch_cmd {
                            if handle_voice_launch_command(
                                cmd,
                                &running_apps,
                                &installed_apps,
                                &state_clone,
                                duration_ms,
                                stt_res.latency_ms,
                            )
                            .await
                            {
                                drop(api_key);
                                busy_flag.store(false, Ordering::Release);
                                state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
                                return;
                            }
                        }
                    } else if let Some(cmd) = launch_cmd {
                        if handle_voice_launch_command(
                            cmd,
                            &running_apps,
                            &installed_apps,
                            &state_clone,
                            duration_ms,
                            stt_res.latency_ms,
                        )
                        .await
                        {
                            drop(api_key);
                            busy_flag.store(false, Ordering::Release);
                            state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
                            return;
                        }
                    }
                    route_ms = route_started.elapsed().as_millis() as u64;
                }
            }

            let target_proc_hint: Option<String> = pending_activate_app
                .as_ref()
                .map(|a| a.process_name.clone())
                .or_else(|| pending_launch_app.as_ref().map(|a| a.process_name.clone()))
                .or_else(|| insert_snapshot.process_name.clone());

            let should_cleanup = !used_local_stt
                && !exact_snippet_match
                && !bypass_cleanup
                && api_key.is_some()
                && cfg.should_run_cleanup(target_proc_hint.as_deref());

            let run_cleanup = async {
                if should_cleanup {
                    let key_ref = api_key.as_ref().expect("api key present");
                    state_clone.tray.set_status("Cleaning up");
                    match state_clone.shared_post_processor(key_ref.as_str(), &cfg) {
                        Ok(processor) => {
                            let cleanup_dictionary =
                                build_cleanup_dictionary(&text_for_cleanup, &cfg);
                            let cleanup_req = CleanupRequest {
                                raw_transcript: text_for_cleanup.clone(),
                                vibe: effective_vibe,
                                language: cfg.language,
                                output_language: cfg.output_language.clone(),
                                custom_prompt: cfg.custom_cleanup_prompt.clone(),
                                dictionary: cleanup_dictionary,
                                target_app_name: target_proc_hint.clone(),
                                context_summary: cleanup_context,
                                model: cfg.llm_model.clone(),
                                fallback_model: cfg.llm_fallback_model.clone(),
                                timeout_ms: cfg.llm_timeout_secs.saturating_mul(1000),
                            };
                            match processor.cleanup(&cleanup_req).await {
                                Ok(cleaned) if !cleaned.text.trim().is_empty() => {
                                    (cleaned.text, Some(cleaned.latency_ms))
                                }
                                Ok(_) => (text_for_cleanup.clone(), None),
                                Err(err) => {
                                    eprintln!("[yap] cleanup_fallback error={err}");
                                    (text_for_cleanup.clone(), None)
                                }
                            }
                        }
                        Err(err) => {
                            eprintln!("[yap] cleanup_init_fallback error={err}");
                            (text_for_cleanup.clone(), None)
                        }
                    }
                } else {
                    (text_for_cleanup.clone(), None)
                }
            };

            let route_exec_started = Instant::now();
            let out = if let Some(closed_app) = pending_launch_app {
                let expected_proc = closed_app.process_name.clone();
                let expected_name = closed_app.name.clone();
                let launch_fut = tokio::task::spawn_blocking(move || {
                    let opened =
                        launch_app_and_wait_for_window(&closed_app, Duration::from_secs(6));
                    let snap = if opened.is_some() {
                        WindowsTextInserter::new().snapshot_target()
                    } else {
                        TargetSnapshot::default()
                    };
                    (opened, snap)
                });

                let (cleaned_out, launch_res) = tokio::join!(run_cleanup, launch_fut);
                let (launched_app, mut routed_snapshot) =
                    launch_res.unwrap_or((None, TargetSnapshot::default()));
                route_ms = route_ms.saturating_add(route_exec_started.elapsed().as_millis() as u64);

                if let Some(ref opened) = launched_app {
                    // If focus drifted while cleanup was finishing, re-activate the opened window.
                    if routed_snapshot.window_handle != opened.window_handle {
                        let reopen_hwnd = opened.window_handle;
                        let (re_ok, re_snap) = tokio::task::spawn_blocking(move || {
                            let ok = activate_window_for_routing(reopen_hwnd);
                            let snap = WindowsTextInserter::new().snapshot_target();
                            (ok, snap)
                        })
                        .await
                        .unwrap_or((false, TargetSnapshot::default()));
                        if re_ok {
                            routed_snapshot = re_snap;
                        }
                    }

                    if routed_snapshot.is_password_field {
                        drop(api_key);
                        eprintln!(
                            "[yap] state=voice_route_blocked_password target_app={}",
                            opened.process_name
                        );
                        if let Some(overlay) = state_clone.overlay_handle() {
                            overlay.show_error_with_label("Blocked");
                        }
                        state_clone.tray.set_status("Blocked (Password Field)");
                        busy_flag.store(false, Ordering::Release);
                        state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
                        return;
                    }

                    let aliases = VoiceRouting::alias_processes_for_app_name(&expected_name);
                    let live_proc = routed_snapshot
                        .process_name
                        .as_deref()
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let matches_target = routed_snapshot.window_handle == opened.window_handle
                        || (!live_proc.is_empty()
                            && (live_proc.eq_ignore_ascii_case(&opened.process_name)
                                || live_proc.eq_ignore_ascii_case(&expected_proc)
                                || aliases.iter().any(|a| live_proc.eq_ignore_ascii_case(a))));

                    if matches_target {
                        eprintln!(
                            "[yap] state=voice_route destination=launch_app target_app={} activated=true route_ms={route_ms}",
                            opened.process_name
                        );
                        use_voice_routed_insert = true;
                        insert_snapshot = routed_snapshot;
                    } else {
                        eprintln!(
                            "[yap] state=voice_route destination=launch_app target_app={} activated=false reason=focus_mismatch route_ms={route_ms}",
                            opened.process_name
                        );
                        force_clipboard_copy = true;
                        insert_snapshot = TargetSnapshot {
                            window_handle: -1,
                            process_id: 0,
                            process_name: Some(opened.process_name.clone()),
                            is_password_field: false,
                            is_elevated: false,
                        };
                    }
                } else {
                    eprintln!(
                        "[yap] state=voice_route destination=launch_app target_app={expected_proc} activated=false route_ms={route_ms}"
                    );
                    force_clipboard_copy = true;
                    insert_snapshot = TargetSnapshot {
                        window_handle: -1,
                        process_id: 0,
                        process_name: Some(expected_proc),
                        is_password_field: false,
                        is_elevated: false,
                    };
                }
                cleaned_out
            } else {
                let cleaned_out = run_cleanup.await;
                if let Some(target_app) = pending_activate_app {
                    let target_hwnd = target_app.window_handle;
                    let target_proc = target_app.process_name.clone();
                    let (activated, routed_snapshot) = tokio::task::spawn_blocking(move || {
                        let ok = activate_window_for_routing(target_hwnd);
                        let snap = WindowsTextInserter::new().snapshot_target();
                        (ok, snap)
                    })
                    .await
                    .unwrap_or((false, TargetSnapshot::default()));
                    route_ms =
                        route_ms.saturating_add(route_exec_started.elapsed().as_millis() as u64);

                    if activated && routed_snapshot.is_password_field {
                        drop(api_key);
                        eprintln!(
                            "[yap] state=voice_route_blocked_password target_app={target_proc}"
                        );
                        if let Some(overlay) = state_clone.overlay_handle() {
                            overlay.show_error_with_label("Blocked");
                        }
                        state_clone.tray.set_status("Blocked (Password Field)");
                        busy_flag.store(false, Ordering::Release);
                        state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
                        return;
                    }

                    eprintln!(
                        "[yap] state=voice_route destination=app target_app={target_proc} activated={activated} route_ms={route_ms}"
                    );
                    if activated {
                        use_voice_routed_insert = true;
                        insert_snapshot = routed_snapshot;
                    } else {
                        force_clipboard_copy = true;
                        insert_snapshot = TargetSnapshot {
                            window_handle: -1,
                            process_id: 0,
                            process_name: Some(target_proc),
                            is_password_field: false,
                            is_elevated: false,
                        };
                    }
                }
                cleaned_out
            };

            // Drop API key as soon as cloud calls finish.
            drop(api_key);
            out
        };

        if *cancel_rx.borrow() {
            eprintln!("[yap] state=cancelled_before_insert");
            if let Some(overlay) = state_clone.overlay_handle() {
                overlay.hide();
            }
            state_clone.tray.set_status("Ready");
            busy_flag.store(false, Ordering::Release);
            return;
        }

        let insertion_text = if skip_trailing_space {
            final_text.clone()
        } else {
            transcript_text_for_insertion(&final_text)
        };
        let press_enter = parsed_cmd.should_press_enter_after_paste;
        let snapshot_for_insert = insert_snapshot.clone();
        let insert_started = Instant::now();
        let outcome = tokio::task::spawn_blocking(move || {
            let inserter = WindowsTextInserter::new();
            if force_clipboard_copy {
                match inserter.copy_to_clipboard_only(&insertion_text) {
                    Ok(_) => InsertionOutcome::FocusChangedCopiedToClipboard,
                    Err(e) => InsertionOutcome::Failed(e.to_string()),
                }
            } else if use_voice_routed_insert {
                inserter.insert_voice_routed(&insertion_text, &snapshot_for_insert, press_enter)
            } else {
                inserter.insert_with_original_field_option(
                    &insertion_text,
                    &snapshot_for_insert,
                    press_enter,
                    insert_original_field_enabled,
                )
            }
        })
        .await
        .unwrap_or_else(|e| InsertionOutcome::Failed(format!("Insert task join failed: {e}")));
        let insert_ms = insert_started.elapsed().as_millis() as u64;

        let release_to_paste_ms = release_instant.elapsed().as_millis();
        eprintln!(
            "[yap] state=done open_ms={} device_select_ms={} resampler_init_ms={} stream_start_ms={} device_rate_hz={} xrun_count={} uia_ms={} route_ms={} insert_ms={} duration_ms={} stt_ms={} cleanup_ms={:?} release_to_paste_ms={} outcome={:?}",
            capture_timing.open_latency_ms,
            capture_timing.device_select_ms,
            capture_timing.resampler_init_ms,
            capture_timing.stream_start_ms,
            capture_timing.device_sample_rate_hz,
            capture_timing.xrun_count,
            uia_ms,
            route_ms,
            insert_ms,
            duration_ms,
            stt_res.latency_ms,
            cleanup_latency_ms,
            release_to_paste_ms,
            outcome
        );

        if matches!(
            outcome,
            InsertionOutcome::InsertedViaClipboard
                | InsertionOutcome::InsertedViaUnicodeTyping
                | InsertionOutcome::Unverified
        ) {
            state_clone.record_last_paste_target(insert_snapshot.clone());
        }

        if cfg.history_enabled && outcome != InsertionOutcome::BlockedPasswordField {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
                .unwrap_or(0);
            let entry = NewHistoryEntry {
                created_at_epoch_ms: now_ms,
                text: final_text,
                raw_text: Some(raw_text),
                target_app: insert_snapshot.process_name,
                vibe: effective_vibe,
                language: cfg.language,
                duration_ms,
                stt_latency_ms: stt_res.latency_ms,
                cleanup_latency_ms,
            };
            if let Err(err) = state_clone.history.insert(&entry) {
                eprintln!("[yap] history_save_error={err}");
            } else {
                state_clone.emit_state_changed();
            }
        }

        let status_after = match &outcome {
            InsertionOutcome::BlockedPasswordField => {
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_error_with_label("Blocked");
                }
                "Blocked (Password Field)"
            }
            InsertionOutcome::Failed(_) => {
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_error();
                }
                "Insert Error"
            }
            InsertionOutcome::ElevatedAppCopiedToClipboard => {
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_done_with_label("Copied");
                }
                "Copied (Admin App)"
            }
            InsertionOutcome::FocusChangedCopiedToClipboard => {
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_done_with_label("Copied");
                }
                "Copied (Focus Changed)"
            }
            InsertionOutcome::InsertedViaClipboard
            | InsertionOutcome::InsertedViaUnicodeTyping
            | InsertionOutcome::Unverified => {
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_done();
                }
                "Ready"
            }
        };
        state_clone.tray.set_status(status_after);
        busy_flag.store(false, Ordering::Release);
        state_clone.schedule_idle_memory_reclaim(Duration::from_secs(60));
        if used_local_stt {
            let state_after_unload = Arc::clone(&state_clone);
            let wait_secs = cfg.local_idle_timeout_secs.saturating_add(3);
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(wait_secs)).await;
                state_after_unload.reclaim_idle_memory();
            });
        }
    });
}

async fn handle_voice_launch_command(
    cmd: yap_core::routing::VoiceLaunchCommand,
    running_apps: &[yap_core::routing::VoiceRouteApp],
    installed_apps: &[yap_core::routing::LaunchableApp],
    state_clone: &Arc<AppRuntimeState>,
    duration_ms: u32,
    stt_ms: u64,
) -> bool {
    if let Some(VoiceRouteDestination::App(running)) =
        VoiceRouting::resolve(&cmd.raw_target, running_apps)
    {
        let hwnd = running.window_handle;
        let ok = tokio::task::spawn_blocking(move || activate_window_for_routing(hwnd))
            .await
            .unwrap_or(false);
        eprintln!(
            "[yap] state=voice_launch kind=running_app ok={ok} duration_ms={duration_ms} stt_ms={stt_ms}"
        );
        if let Some(overlay) = state_clone.overlay_handle() {
            if ok {
                overlay.show_done_with_label("Opened");
            } else {
                overlay.show_error_with_label("Open Failed");
            }
        }
        state_clone
            .tray
            .set_status(if ok { "Ready" } else { "Open Failed" });
        return true;
    }

    if let Some(closed_app) = VoiceRouting::resolve_launchable_app(&cmd.raw_target, installed_apps)
    {
        let target = closed_app.launch_target;
        let res = tokio::task::spawn_blocking(move || launch_target_path_or_uri(&target))
            .await
            .unwrap_or_else(|e| Err(YapError::InsertionError(format!("Launch task failed: {e}"))));
        match res {
            Ok(()) => {
                eprintln!(
                    "[yap] state=voice_launch kind=closed_app duration_ms={duration_ms} stt_ms={stt_ms}"
                );
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_done_with_label("Opened");
                }
                state_clone.tray.set_status("Ready");
            }
            Err(err) => {
                eprintln!("[yap] state=voice_launch_error kind=closed_app error={err}");
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_error_with_label("Open Failed");
                }
                state_clone.tray.set_status("Open Failed");
            }
        }
        return true;
    }

    let raw_target = cmd.raw_target;
    let explicit_file_hint = cmd.explicit_file_hint;
    let file_res = tokio::task::spawn_blocking(move || {
        resolve_safe_user_file_or_folder(&raw_target, explicit_file_hint)
            .map(|path| launch_target_path_or_uri(&path.to_string_lossy()))
    })
    .await
    .unwrap_or(None);

    if let Some(res) = file_res {
        // Privacy invariant: NEVER log file or folder paths.
        match res {
            Ok(()) => {
                eprintln!(
                    "[yap] state=voice_launch kind=file_or_folder duration_ms={duration_ms} stt_ms={stt_ms}"
                );
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_done_with_label("Opened");
                }
                state_clone.tray.set_status("Ready");
            }
            Err(err) => {
                eprintln!("[yap] state=voice_launch_error kind=file_or_folder error={err}");
                if let Some(overlay) = state_clone.overlay_handle() {
                    overlay.show_error_with_label("Open Failed");
                }
                state_clone.tray.set_status("Open Failed");
            }
        }
        return true;
    }

    false
}

/// Pure helper gating Phase 6 selected-text capture (never reads password or elevated fields).
#[must_use]
pub const fn should_capture_selected_text(snapshot: &TargetSnapshot, cfg: &AppConfig) -> bool {
    cfg.edit_mode_enabled && !snapshot.is_password_field && !snapshot.is_elevated
}

/// Pure helper gating Phase 6 opt-in UIA window/field context capture (strictly OFF by default,
/// never reads password or elevated fields).
#[must_use]
pub const fn should_capture_uia_context(snapshot: &TargetSnapshot, cfg: &AppConfig) -> bool {
    cfg.uia_context_enabled && !snapshot.is_password_field && !snapshot.is_elevated
}

/// Pure helper applying partial Phase 6 power-feature toggles to `AppConfig`.
pub fn apply_power_settings(
    cfg: &mut AppConfig,
    edit_mode: Option<bool>,
    voice_routing: Option<bool>,
    original_field: Option<bool>,
    uia_context: Option<bool>,
) {
    if let Some(enabled) = edit_mode {
        cfg.edit_mode_enabled = enabled;
    }
    if let Some(enabled) = voice_routing {
        cfg.voice_routing_enabled = enabled;
    }
    if let Some(enabled) = original_field {
        cfg.original_field_insertion_enabled = enabled;
    }
    if let Some(enabled) = uia_context {
        cfg.uia_context_enabled = enabled;
    }
}

/// Validates a short single-line clipboard term (`1..=80` chars) for adding to the personal
/// dictionary. Returns `None` for empty, multi-line, or overly long text.
#[must_use]
pub fn sanitize_clipboard_dictionary_word(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.contains('\r') {
        return None;
    }
    if trimmed.chars().count() > 80 {
        return None;
    }
    Some(trimmed.to_owned())
}

fn post_processor_fingerprint(
    api_key: &str,
    base_url: &str,
    model: &str,
    fallback_model: Option<&str>,
    timeout_ms: u64,
) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = FNV_OFFSET;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(FNV_PRIME);
    };

    feed(api_key.as_bytes());
    feed(base_url.as_bytes());
    feed(model.as_bytes());
    feed(fallback_model.unwrap_or_default().as_bytes());
    feed(&timeout_ms.to_le_bytes());
    hash
}

/// Sends a synthetic `Ctrl+Z` chord to the active foreground window via Win32 `SendInput`.
fn send_ctrl_z() -> bool {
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

/// Reads `CF_UNICODETEXT` from the Windows clipboard without modifying or logging its contents.
fn read_clipboard_unicode_text() -> Option<String> {
    #[cfg(windows)]
    {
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

        // Retry briefly in case another app temporarily holds the clipboard lock.
        let mut opened = false;
        for _ in 0..5 {
            // SAFETY: Standard Win32 clipboard lock for read-only inspection.
            if unsafe { OpenClipboard(0) } != 0 {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(12));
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

/// Pure helper updating a personal dictionary entry in place (deduping case-insensitively).
pub fn apply_update_dictionary_word(
    dictionary: &mut Vec<DictionaryEntry>,
    old_term: &str,
    term: &str,
    phonetic_hint: Option<&str>,
) -> Result<(), YapError> {
    let new_term = term.trim();
    if new_term.is_empty() {
        return Err(YapError::ConfigError(
            "Dictionary word cannot be empty".into(),
        ));
    }
    let old_trimmed = old_term.trim();
    let hint = phonetic_hint
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(ToOwned::to_owned);

    let old_idx = dictionary
        .iter()
        .position(|e| e.term.eq_ignore_ascii_case(old_trimmed));

    if let Some(idx) = old_idx {
        dictionary[idx].term = new_term.to_owned();
        dictionary[idx].phonetic_hint = hint;
        // Deduplicate if renaming onto an already-existing entry at another index.
        let mut i = 0;
        while i < dictionary.len() {
            if i != idx && dictionary[i].term.eq_ignore_ascii_case(new_term) {
                dictionary.remove(i);
            } else {
                i += 1;
            }
        }
    } else if let Some(existing) = dictionary
        .iter_mut()
        .find(|e| e.term.eq_ignore_ascii_case(new_term))
    {
        existing.term = new_term.to_owned();
        existing.phonetic_hint = hint;
    } else {
        dictionary.push(DictionaryEntry {
            term: new_term.to_owned(),
            phonetic_hint: hint,
        });
    }
    Ok(())
}

/// Pure helper importing personal dictionary entries (trimming, skipping empties, case-insensitive dedup).
pub fn apply_import_dictionary_words(
    dictionary: &mut Vec<DictionaryEntry>,
    entries: &[DictionaryEntry],
) -> usize {
    let mut touched = 0usize;
    for entry in entries {
        let trimmed = entry.term.trim();
        if trimmed.is_empty() {
            continue;
        }
        let hint = entry
            .phonetic_hint
            .as_deref()
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(ToOwned::to_owned);
        if let Some(existing) = dictionary
            .iter_mut()
            .find(|e| e.term.eq_ignore_ascii_case(trimmed))
        {
            if hint.is_some() && existing.phonetic_hint != hint {
                existing.phonetic_hint = hint;
                touched += 1;
            }
        } else {
            dictionary.push(DictionaryEntry {
                term: trimmed.to_owned(),
                phonetic_hint: hint,
            });
            touched += 1;
        }
    }
    touched
}

/// Pure helper updating a voice snippet in place while preserving its `enabled` state.
pub fn apply_update_snippet(
    snippets: &mut Vec<VoiceSnippet>,
    old_trigger: &str,
    trigger: &str,
    replacement: &str,
    match_mode: SnippetMatchMode,
) -> Result<(), YapError> {
    let new_norm = normalize_snippet_trigger(trigger);
    if new_norm.is_empty() {
        return Err(YapError::ConfigError(
            "Snippet trigger cannot be empty".into(),
        ));
    }
    if replacement.trim().is_empty() {
        return Err(YapError::ConfigError(
            "Snippet replacement cannot be empty".into(),
        ));
    }
    let old_norm = normalize_snippet_trigger(old_trigger);
    let old_idx = snippets
        .iter()
        .position(|s| normalize_snippet_trigger(&s.trigger) == old_norm);

    if let Some(idx) = old_idx {
        snippets[idx].trigger = trigger.trim().to_owned();
        snippets[idx].replacement = replacement.to_owned();
        snippets[idx].match_mode = match_mode;
        // Deduplicate if renamed onto another existing snippet's trigger.
        let mut i = 0;
        while i < snippets.len() {
            if i != idx && normalize_snippet_trigger(&snippets[i].trigger) == new_norm {
                snippets.remove(i);
            } else {
                i += 1;
            }
        }
    } else if let Some(existing) = snippets
        .iter_mut()
        .find(|s| normalize_snippet_trigger(&s.trigger) == new_norm)
    {
        existing.trigger = trigger.trim().to_owned();
        existing.replacement = replacement.to_owned();
        existing.match_mode = match_mode;
    } else {
        let snippet = match match_mode {
            SnippetMatchMode::InlinePhrase => VoiceSnippet::inline(trigger.trim(), replacement),
            SnippetMatchMode::ExactUtterance => VoiceSnippet::new(trigger.trim(), replacement),
        };
        snippets.push(snippet);
    }
    Ok(())
}

/// Pure helper upserting imported snippets by normalized trigger and skipping empties.
pub fn apply_import_snippets(
    snippets: &mut Vec<VoiceSnippet>,
    entries: &[(String, String, SnippetMatchMode)],
) -> usize {
    let mut touched = 0usize;
    for (trigger, replacement, mode) in entries {
        let norm = normalize_snippet_trigger(trigger);
        if norm.is_empty() || replacement.trim().is_empty() {
            continue;
        }
        if let Some(existing) = snippets
            .iter_mut()
            .find(|s| normalize_snippet_trigger(&s.trigger) == norm)
        {
            existing.trigger = trigger.trim().to_owned();
            existing.replacement = replacement.to_owned();
            existing.match_mode = *mode;
            existing.enabled = true;
        } else {
            let snippet = match mode {
                SnippetMatchMode::InlinePhrase => VoiceSnippet::inline(trigger.trim(), replacement),
                SnippetMatchMode::ExactUtterance => VoiceSnippet::new(trigger.trim(), replacement),
            };
            snippets.push(snippet);
        }
        touched += 1;
    }
    touched
}

/// Builds the per-request cleanup dictionary by combining the user's personal dictionary
/// with up to 8 locally-matched Indian-name phonetic candidates (when enabled).
///
/// Leaves `cfg.dictionary` untouched and NEVER logs matched names or transcript text.
#[must_use]
pub fn build_cleanup_dictionary(raw_text: &str, cfg: &AppConfig) -> Vec<DictionaryEntry> {
    let mut combined = cfg.dictionary.clone();
    if cfg.indian_names_lexicon_enabled {
        let matched = match_indian_names(raw_text, &cfg.dictionary, 8);
        combined.extend(matched);
    }
    combined
}

/// Resolves voice snippets right after STT.
///
/// Returns `(text, skip_llm_cleanup)`:
/// - `ExactMatch` -> `(replacement, true)` so exact snippets paste verbatim without LLM latency.
/// - `InlineExpanded` -> `(expanded, false)` so inline phrases pass onward cleanly.
/// - `NoMatch` -> `(raw_text, false)`.
#[must_use]
pub fn resolve_snippet_before_cleanup(raw_text: &str, snippets: &[VoiceSnippet]) -> (String, bool) {
    match apply_snippets(raw_text, snippets) {
        SnippetExpansion::ExactMatch(expanded) => {
            eprintln!("[yap] snippet_match=exact");
            (expanded, true)
        }
        SnippetExpansion::InlineExpanded(expanded) => {
            eprintln!("[yap] snippet_match=inline");
            (expanded, false)
        }
        SnippetExpansion::NoMatch => (raw_text.to_owned(), false),
    }
}

/// Validates a stored API key via `GET {base_url}/models` using a lightweight runtime.
pub fn check_stored_api_key() -> Result<(), YapError> {
    let settings = SettingsStore::default_location()?;
    let config = settings.load()?;
    let secret_store = WindowsSecretStore::new();
    let api_key = secret_store
        .get_secret(GROQ_API_KEY_SECRET_NAME)?
        .filter(|k| !k.trim().is_empty())
        .ok_or(YapError::MissingApiKey)?;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| YapError::ConfigError(format!("Failed to initialize async runtime: {e}")))?;

    rt.block_on(async {
        let cfg =
            GroqTranscriberConfig::new(api_key.as_str()).with_base_url(config.stt_base_url.clone());
        let transcriber = GroqTranscriber::new(cfg)?;
        transcriber.validate_credentials().await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_right_ctrl_and_escape_hook_events() {
        let state = ShortcutInputState::default();
        let rctrl = KeyHookEvent {
            vk_code: 0xA3,
            scan_code: 0x1D,
            is_down: true,
            is_extended: true,
            timestamp_ms: 100,
            key: MappedKey::Modifier(ModifierKey::Control(ModifierSide::Right)),
        };
        assert_eq!(
            map_hook_event(rctrl, &state),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_RCONTROL,
                is_down: true,
            }
        );

        let esc = KeyHookEvent {
            vk_code: 0x1B,
            scan_code: 0x01,
            is_down: true,
            is_extended: false,
            timestamp_ms: 120,
            key: MappedKey::Escape,
        };
        assert_eq!(
            map_hook_event(esc, &state),
            ShortcutInputEvent::KeyChanged {
                key_code: VK_ESCAPE,
                is_down: true,
                is_repeat: false,
            }
        );
    }

    #[test]
    fn exact_snippet_bypasses_cleanup_and_inline_passes_onward() {
        let snippets = vec![
            VoiceSnippet::new("my email", "student@example.edu"),
            VoiceSnippet::inline("omw", "on my way"),
        ];

        let (exact_text, skip_cleanup) = resolve_snippet_before_cleanup("My email.", &snippets);
        assert_eq!(exact_text, "student@example.edu");
        assert!(skip_cleanup);

        let (inline_text, skip_cleanup_inline) =
            resolve_snippet_before_cleanup("Hey I am omw right now", &snippets);
        assert_eq!(inline_text, "Hey I am on my way right now");
        assert!(!skip_cleanup_inline);

        let (normal_text, skip_cleanup_normal) =
            resolve_snippet_before_cleanup("Normal dictation sentence", &snippets);
        assert_eq!(normal_text, "Normal dictation sentence");
        assert!(!skip_cleanup_normal);
    }

    #[test]
    fn hotkey_recorder_captures_modifier_only_combo_and_cancel() {
        use yap_core::shortcut::{ShortcutPreset, VK_F23, VK_F5, VK_SPACE};

        // 1. Standalone Right Alt captured cleanly on release
        let mut rec = HotkeyRecorder::new();
        let ralt_down = KeyHookEvent {
            vk_code: 0xA5,
            scan_code: 0x38,
            is_down: true,
            is_extended: true,
            timestamp_ms: 1,
            key: MappedKey::Modifier(ModifierKey::Alt(ModifierSide::Right)),
        };
        let ralt_up = KeyHookEvent {
            is_down: false,
            ..ralt_down
        };
        assert_eq!(rec.feed(ralt_down), HotkeyRecordStep::Pending);
        assert_eq!(
            rec.feed(ralt_up),
            HotkeyRecordStep::Captured(ShortcutPreset::RightAlt.binding())
        );

        // 2. Ctrl + Space captured on Space key-down
        let mut rec2 = HotkeyRecorder::new();
        let lctrl_down = KeyHookEvent {
            vk_code: 0xA2,
            scan_code: 0x1D,
            is_down: true,
            is_extended: false,
            timestamp_ms: 10,
            key: MappedKey::Modifier(ModifierKey::Control(ModifierSide::Left)),
        };
        let space_down = KeyHookEvent {
            vk_code: u32::from(VK_SPACE),
            scan_code: 0x39,
            is_down: true,
            is_extended: false,
            timestamp_ms: 15,
            key: MappedKey::Other(u32::from(VK_SPACE)),
        };
        assert_eq!(rec2.feed(lctrl_down), HotkeyRecordStep::Pending);
        assert_eq!(
            rec2.feed(space_down),
            HotkeyRecordStep::Captured(ShortcutPreset::CtrlSpace.binding())
        );

        // 3. Single F5 key captured immediately
        let mut rec3 = HotkeyRecorder::new();
        let f5_down = KeyHookEvent {
            vk_code: u32::from(VK_F5),
            scan_code: 0x3F,
            is_down: true,
            is_extended: false,
            timestamp_ms: 20,
            key: MappedKey::Other(u32::from(VK_F5)),
        };
        assert_eq!(
            rec3.feed(f5_down),
            HotkeyRecordStep::Captured(ShortcutPreset::F5.binding())
        );

        // 4. Copilot key combo (Win + Shift + F23) captured cleanly
        let mut rec4 = HotkeyRecorder::new();
        let lwin_down = KeyHookEvent {
            vk_code: 0x5B,
            scan_code: 0x5B,
            is_down: true,
            is_extended: true,
            timestamp_ms: 30,
            key: MappedKey::Modifier(ModifierKey::Win(ModifierSide::Left)),
        };
        let lshift_down = KeyHookEvent {
            vk_code: 0xA0,
            scan_code: 0x2A,
            is_down: true,
            is_extended: false,
            timestamp_ms: 31,
            key: MappedKey::Modifier(ModifierKey::Shift(ModifierSide::Left)),
        };
        let f23_down = KeyHookEvent {
            vk_code: u32::from(VK_F23),
            scan_code: 0x6E,
            is_down: true,
            is_extended: false,
            timestamp_ms: 32,
            key: MappedKey::Other(u32::from(VK_F23)),
        };
        assert_eq!(rec4.feed(lwin_down), HotkeyRecordStep::Pending);
        assert_eq!(rec4.feed(lshift_down), HotkeyRecordStep::Pending);
        match rec4.feed(f23_down) {
            HotkeyRecordStep::Captured(b) => {
                assert_eq!(b.key_code, VK_F23);
                assert_eq!(
                    b.modifiers,
                    ShortcutModifiers::WIN.union(ShortcutModifiers::SHIFT)
                );
            }
            other => panic!("expected Captured Win+Shift+F23, got {other:?}"),
        }

        // 5. Esc cancels recording
        let mut rec5 = HotkeyRecorder::new();
        let esc_down = KeyHookEvent {
            vk_code: 0x1B,
            scan_code: 0x01,
            is_down: true,
            is_extended: false,
            timestamp_ms: 40,
            key: MappedKey::Escape,
        };
        assert_eq!(rec5.feed(esc_down), HotkeyRecordStep::Cancelled);
    }

    #[test]
    fn sanitize_clipboard_dictionary_word_enforces_length_and_single_line() {
        assert_eq!(
            sanitize_clipboard_dictionary_word("  HushFlow  ").as_deref(),
            Some("HushFlow")
        );
        assert_eq!(sanitize_clipboard_dictionary_word("   "), None);
        assert_eq!(sanitize_clipboard_dictionary_word("line1\nline2"), None);
        assert_eq!(sanitize_clipboard_dictionary_word("line1\r\nline2"), None);
        assert_eq!(
            sanitize_clipboard_dictionary_word(&"a".repeat(80)).map(|s| s.len()),
            Some(80)
        );
        assert_eq!(sanitize_clipboard_dictionary_word(&"a".repeat(81)), None);
    }

    #[test]
    fn post_processor_fingerprint_changes_when_config_or_key_changes() {
        let base = post_processor_fingerprint(
            "key-a",
            "https://api.groq.com/openai/v1",
            "m1",
            None,
            20_000,
        );
        let same = post_processor_fingerprint(
            "key-a",
            "https://api.groq.com/openai/v1",
            "m1",
            None,
            20_000,
        );
        let diff_key = post_processor_fingerprint(
            "key-b",
            "https://api.groq.com/openai/v1",
            "m1",
            None,
            20_000,
        );
        let diff_model = post_processor_fingerprint(
            "key-a",
            "https://api.groq.com/openai/v1",
            "m2",
            None,
            20_000,
        );
        assert_eq!(base, same);
        assert_ne!(base, diff_key);
        assert_ne!(base, diff_model);
    }

    #[test]
    fn build_cleanup_dictionary_appends_indian_name_hints_when_enabled() {
        let mut cfg = AppConfig::default();
        cfg.dictionary.push(DictionaryEntry {
            term: "HushFlow".to_owned(),
            phonetic_hint: None,
        });

        let enabled_dict = build_cleanup_dictionary("Tell Sidarth about HushFlow", &cfg);
        assert!(enabled_dict.iter().any(|e| e.term == "HushFlow"));
        assert!(enabled_dict
            .iter()
            .any(|e| e.term == "Siddharth" && e.phonetic_hint.as_deref() == Some("Sidarth")));
        assert_eq!(
            cfg.dictionary.len(),
            1,
            "user config dictionary must remain untouched"
        );

        cfg.indian_names_lexicon_enabled = false;
        let disabled_dict = build_cleanup_dictionary("Tell Sidarth about HushFlow", &cfg);
        assert_eq!(disabled_dict.len(), 1);
        assert_eq!(disabled_dict[0].term, "HushFlow");
    }

    #[test]
    fn dictionary_and_snippet_update_import_helpers_dedupe_and_preserve_state() {
        let mut dict = vec![
            DictionaryEntry {
                term: "HushFlow".into(),
                phonetic_hint: None,
            },
            DictionaryEntry {
                term: "Tauri".into(),
                phonetic_hint: None,
            },
        ];

        apply_update_dictionary_word(&mut dict, "hushflow", "Yap", Some("Yapp")).unwrap();
        assert_eq!(dict.len(), 2);
        assert_eq!(dict[0].term, "Yap");
        assert_eq!(dict[0].phonetic_hint.as_deref(), Some("Yapp"));

        let imported = apply_import_dictionary_words(
            &mut dict,
            &[
                DictionaryEntry {
                    term: "  ".into(),
                    phonetic_hint: None,
                },
                DictionaryEntry {
                    term: "yap".into(),
                    phonetic_hint: Some("YapHint".into()),
                },
                DictionaryEntry {
                    term: "Saksham".into(),
                    phonetic_hint: None,
                },
            ],
        );
        assert_eq!(imported, 2);
        assert_eq!(dict.len(), 3);
        assert_eq!(dict[0].phonetic_hint.as_deref(), Some("YapHint"));

        let mut s1 = VoiceSnippet::new("my email", "old@example.com");
        s1.enabled = false;
        let mut snippets = vec![s1];

        apply_update_snippet(
            &mut snippets,
            "My Email.",
            "work email",
            "new@example.com",
            SnippetMatchMode::InlinePhrase,
        )
        .unwrap();
        assert_eq!(snippets.len(), 1);
        assert_eq!(snippets[0].trigger, "work email");
        assert_eq!(snippets[0].replacement, "new@example.com");
        assert_eq!(snippets[0].match_mode, SnippetMatchMode::InlinePhrase);
        assert!(
            !snippets[0].enabled,
            "update_snippet must preserve enabled state"
        );

        let imported_snips = apply_import_snippets(
            &mut snippets,
            &[
                ("".into(), "skip".into(), SnippetMatchMode::ExactUtterance),
                (
                    "work email".into(),
                    "updated@example.com".into(),
                    SnippetMatchMode::ExactUtterance,
                ),
                (
                    "omw".into(),
                    "on my way".into(),
                    SnippetMatchMode::InlinePhrase,
                ),
            ],
        );
        assert_eq!(imported_snips, 2);
        assert_eq!(snippets.len(), 2);
        assert_eq!(snippets[0].replacement, "updated@example.com");
        assert_eq!(snippets[1].trigger, "omw");
    }

    #[test]
    fn phase_6_power_gating_blocks_password_elevated_and_defaults_uia_off() {
        let mut cfg = AppConfig::default();
        let normal = TargetSnapshot {
            window_handle: 1001,
            process_id: 42,
            process_name: Some("notepad.exe".into()),
            is_password_field: false,
            is_elevated: false,
        };
        let password = TargetSnapshot {
            is_password_field: true,
            ..normal.clone()
        };
        let elevated = TargetSnapshot {
            is_elevated: true,
            ..normal.clone()
        };

        assert!(should_capture_selected_text(&normal, &cfg));
        assert!(!should_capture_selected_text(&password, &cfg));
        assert!(!should_capture_selected_text(&elevated, &cfg));

        // Opt-in UIA context MUST be strictly OFF by default.
        assert!(!should_capture_uia_context(&normal, &cfg));

        apply_power_settings(&mut cfg, Some(false), Some(false), Some(true), Some(true));
        assert!(!cfg.edit_mode_enabled);
        assert!(!cfg.voice_routing_enabled);
        assert!(cfg.original_field_insertion_enabled);
        assert!(cfg.uia_context_enabled);

        assert!(!should_capture_selected_text(&normal, &cfg));
        assert!(should_capture_uia_context(&normal, &cfg));
        assert!(!should_capture_uia_context(&password, &cfg));
        assert!(!should_capture_uia_context(&elevated, &cfg));
    }
}
