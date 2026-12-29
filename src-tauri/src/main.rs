//! Yap — Phase 1 Tray-Only Windows Voice Dictation Daemon (Tauri v2).
//!
//! Zero WebView2 windows are created at startup (`tauri.conf.json` has `"windows": []`),
//! keeping idle private working set well under 30 MB and idle CPU near 0%.

mod cli;
mod commands;
mod pipeline;
mod platform;
mod tray;
mod windows;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::platform::{
    enable_per_monitor_dpi_awareness, is_current_process_elevated, secret_store_label,
    KeyboardHook, NotchOverlay, PlatformSecretStore,
};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, RunEvent};
use yap_core::config::{DictionaryEntry, VibePreset};
use yap_core::identity::{APP_NAME, GROQ_API_KEY_SECRET_NAME, TRAY_TOOLTIP};
use yap_core::lexicon::indian_names_count;
use yap_core::shortcut::ShortcutBinding;
use yap_core::snippets::{normalize_snippet_trigger, SnippetMatchMode, VoiceSnippet};
use yap_core::traits::{SecretStore, ZeroizingString};
use yap_storage::{SettingsStore, SqliteHistoryStore};
use yap_stt_cloud::build_http_client;

use crate::cli::{parse_args, usage_text, CliMode};
use crate::pipeline::{
    check_stored_api_key, AppRuntimeState, DictationEngine, HotkeyRecordStep, HotkeyRecorder,
};
use crate::tray::{
    build_tray_icon, build_tray_menu, hotkey_preset_from_menu_id, language_from_menu_id,
    overlay_style_from_menu_id, stt_model_from_menu_id, vibe_from_menu_id, ID_ADD_CLIPBOARD_WORD,
    ID_HISTORY, ID_PASTE_AGAIN, ID_PAUSE_RESUME, ID_PREVIEW_NOTCH, ID_QUIT, ID_SETTINGS,
};
use crate::windows::{open_onboarding_window, open_settings_window};

fn main() -> ExitCode {
    enable_per_monitor_dpi_awareness();

    let mode = match parse_args(std::env::args().skip(1)) {
        Ok(m) => m,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };

    match mode {
        CliMode::Help => {
            print!("{}", usage_text());
            ExitCode::SUCCESS
        }
        CliMode::SetApiKey => run_set_api_key(),
        CliMode::CheckKey => run_check_key(),
        CliMode::SetHotkey { spec } => run_set_hotkey(&spec),
        CliMode::ShowHotkey => run_show_hotkey(),
        CliMode::RecordHotkey => run_record_hotkey(),
        CliMode::PreviewNotch => run_preview_notch(),
        CliMode::SetSttModel { model_id } => run_set_stt_model(&model_id),
        CliMode::AddWord {
            term,
            phonetic_hint,
        } => run_add_word(&term, phonetic_hint.as_deref()),
        CliMode::ListWords => run_list_words(),
        CliMode::RemoveWord { term } => run_remove_word(&term),
        CliMode::SetAppVibe { exe, vibe } => run_set_app_vibe(&exe, vibe),
        CliMode::ClearAppVibe { exe } => run_clear_app_vibe(&exe),
        CliMode::AddSnippet {
            trigger,
            replacement,
            inline,
        } => run_add_snippet(&trigger, &replacement, inline),
        CliMode::ListSnippets => run_list_snippets(),
        CliMode::RemoveSnippet { trigger } => run_remove_snippet(&trigger),
        CliMode::ScoreWer { manifest_path } => run_score_wer(&manifest_path),
        CliMode::Health => run_health_check(),
        CliMode::Daemon {
            bench_idle,
            open_settings,
            open_onboarding,
        } => run_tray_daemon(bench_idle, open_settings, open_onboarding),
    }
}

fn run_set_api_key() -> ExitCode {
    eprint!("Paste {APP_NAME} API key on stdin and press Enter (not echoed to logs): ");
    let _ = io::stderr().flush();

    let mut raw_input = String::new();
    if let Err(err) = io::stdin().read_line(&mut raw_input) {
        eprintln!("Failed to read API key from stdin: {err}");
        return ExitCode::FAILURE;
    }

    let trimmed = raw_input.trim().to_owned();
    // Wrap in ZeroizingString immediately and clear the temporary raw buffer.
    let key = ZeroizingString::new(trimmed);
    // Overwrite raw_input bytes before dropping.
    let _zero_raw = ZeroizingString::new(raw_input);

    if key.is_empty() {
        eprintln!("API key cannot be empty.");
        return ExitCode::FAILURE;
    }

    let store = PlatformSecretStore::new();
    let store_label = secret_store_label();
    match store.set_secret(GROQ_API_KEY_SECRET_NAME, key.as_str()) {
        Ok(()) => {
            println!("Saved {APP_NAME} API key securely to {store_label}.");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save API key to {store_label}: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_check_key() -> ExitCode {
    match check_stored_api_key() {
        Ok(()) => {
            println!("{APP_NAME} API key verified successfully via GET /models.");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{APP_NAME} API key check failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_set_hotkey(spec: &str) -> ExitCode {
    let binding = match ShortcutBinding::parse_manual_hotkey(spec) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("Invalid hotkey '{spec}': {err}");
            return ExitCode::FAILURE;
        }
    };

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    let display = binding.display_name();
    config.hold_shortcut = binding;
    match settings.save(&config) {
        Ok(()) => {
            println!("Saved {APP_NAME} talk hotkey: {display}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_show_hotkey() -> ExitCode {
    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{APP_NAME} talk hotkey: {}",
        config.hold_shortcut.display_name()
    );
    ExitCode::SUCCESS
}

fn run_record_hotkey() -> ExitCode {
    eprintln!(
        "Press the key or combo you want to use as your {APP_NAME} talk key (Esc to cancel)..."
    );
    let _ = io::stderr().flush();

    let (_hook, rx) = match KeyboardHook::start_default() {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("Failed to start keyboard listener: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut recorder = HotkeyRecorder::new();
    let deadline = Instant::now() + Duration::from_secs(30);

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            eprintln!("Timed out waiting for a key press (30s) — hotkey unchanged.");
            return ExitCode::FAILURE;
        }

        let event = match rx.recv_timeout(remaining) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => {
                eprintln!("Timed out waiting for a key press (30s) — hotkey unchanged.");
                return ExitCode::FAILURE;
            }
            Err(RecvTimeoutError::Disconnected) => {
                eprintln!("Keyboard listener stopped unexpectedly.");
                return ExitCode::FAILURE;
            }
        };

        match recorder.feed(event) {
            HotkeyRecordStep::Pending => {}
            HotkeyRecordStep::Cancelled => {
                println!("Cancelled — {APP_NAME} talk hotkey unchanged.");
                return ExitCode::SUCCESS;
            }
            HotkeyRecordStep::Captured(binding) => {
                let settings = match SettingsStore::default_location() {
                    Ok(s) => s,
                    Err(err) => {
                        eprintln!("Failed to locate settings file: {err}");
                        return ExitCode::FAILURE;
                    }
                };
                let mut config = match settings.load() {
                    Ok(c) => c,
                    Err(err) => {
                        eprintln!("Failed to load settings: {err}");
                        return ExitCode::FAILURE;
                    }
                };

                let display = binding.display_name();
                config.hold_shortcut = binding;
                match settings.save(&config) {
                    Ok(()) => {
                        println!("Saved {APP_NAME} talk hotkey: {display}");
                        return ExitCode::SUCCESS;
                    }
                    Err(err) => {
                        eprintln!("Failed to save settings: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            }
        }
    }
}

fn run_preview_notch() -> ExitCode {
    let config = SettingsStore::default_location()
        .and_then(|s| s.load())
        .unwrap_or_default();

    let (_overlay, handle) = match NotchOverlay::start(config.overlay_style) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("Failed to start {APP_NAME} Dynamic Notch overlay: {err}");
            return ExitCode::FAILURE;
        }
    };

    println!(
        "Previewing {APP_NAME} Apple Dynamic Island ({:?}) — Listening -> Locked -> Thinking -> Done (~4.6s)...",
        config.overlay_style
    );
    handle.preview_demo();
    std::thread::sleep(Duration::from_millis(4700));
    ExitCode::SUCCESS
}

fn run_set_stt_model(model_id: &str) -> ExitCode {
    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    config.stt_model = model_id.trim().to_owned();
    match settings.save(&config) {
        Ok(()) => {
            println!("Saved {APP_NAME} STT model: {}", config.stt_model);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_add_word(term: &str, phonetic_hint: Option<&str>) -> ExitCode {
    let trimmed = term.trim();
    if trimmed.is_empty() {
        eprintln!("Dictionary word cannot be empty.");
        return ExitCode::FAILURE;
    }
    let hint = phonetic_hint
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(ToOwned::to_owned);

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(existing) = config
        .dictionary
        .iter_mut()
        .find(|entry| entry.term.eq_ignore_ascii_case(trimmed))
    {
        existing.term = trimmed.to_owned();
        existing.phonetic_hint = hint;
    } else {
        config.dictionary.push(DictionaryEntry {
            term: trimmed.to_owned(),
            phonetic_hint: hint,
        });
    }

    match settings.save(&config) {
        Ok(()) => {
            println!(
                "Saved {APP_NAME} personal dictionary entry ({} total words).",
                config.dictionary.len()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_list_words() -> ExitCode {
    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    let lexicon_note = if config.indian_names_lexicon_enabled {
        format!(
            "(+ {} built-in Indian names via smart local phonetic matching)",
            indian_names_count()
        )
    } else {
        "(built-in Indian names phonetic lexicon disabled)".to_owned()
    };

    if config.dictionary.is_empty() {
        println!("No {APP_NAME} personal dictionary words configured {lexicon_note}.");
        return ExitCode::SUCCESS;
    }

    println!(
        "{APP_NAME} personal dictionary ({} custom words) {lexicon_note}:",
        config.dictionary.len()
    );
    for entry in &config.dictionary {
        match &entry.phonetic_hint {
            Some(hint) => println!("  - {} (hint: {hint})", entry.term),
            None => println!("  - {}", entry.term),
        }
    }
    ExitCode::SUCCESS
}

fn run_remove_word(term: &str) -> ExitCode {
    let trimmed = term.trim();
    if trimmed.is_empty() {
        eprintln!("Dictionary word cannot be empty.");
        return ExitCode::FAILURE;
    }

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    let before = config.dictionary.len();
    config
        .dictionary
        .retain(|entry| !entry.term.eq_ignore_ascii_case(trimmed));

    if config.dictionary.len() == before {
        eprintln!("No personal dictionary word found matching '{trimmed}'.");
        return ExitCode::FAILURE;
    }

    match settings.save(&config) {
        Ok(()) => {
            println!(
                "Removed personal dictionary word ({} remaining).",
                config.dictionary.len()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_set_app_vibe(exe: &str, vibe: VibePreset) -> ExitCode {
    let key = exe.trim().to_ascii_lowercase();
    if key.is_empty() {
        eprintln!("Executable name cannot be empty (e.g. windowsterminal.exe).");
        return ExitCode::FAILURE;
    }

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    config.per_app_vibes.insert(key.clone(), vibe);
    match settings.save(&config) {
        Ok(()) => {
            println!(
                "Saved {APP_NAME} per-app vibe: {key} -> {}",
                vibe.display_name()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_clear_app_vibe(exe: &str) -> ExitCode {
    let key = exe.trim().to_ascii_lowercase();
    if key.is_empty() {
        eprintln!("Executable name cannot be empty.");
        return ExitCode::FAILURE;
    }

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    let removed = config.per_app_vibes.remove(&key).is_some()
        || key
            .strip_suffix(".exe")
            .is_some_and(|stem| config.per_app_vibes.remove(stem).is_some());

    if !removed {
        eprintln!("No per-app vibe override found for '{key}'.");
        return ExitCode::FAILURE;
    }

    match settings.save(&config) {
        Ok(()) => {
            println!("Cleared {APP_NAME} per-app vibe override for '{key}'.");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_add_snippet(trigger: &str, replacement: &str, inline: bool) -> ExitCode {
    let normalized = normalize_snippet_trigger(trigger);
    if normalized.is_empty() {
        eprintln!("Snippet trigger cannot be empty.");
        return ExitCode::FAILURE;
    }
    if replacement.trim().is_empty() {
        eprintln!("Snippet replacement cannot be empty.");
        return ExitCode::FAILURE;
    }

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mode = if inline {
        SnippetMatchMode::InlinePhrase
    } else {
        SnippetMatchMode::ExactUtterance
    };

    if let Some(existing) = config
        .snippets
        .iter_mut()
        .find(|s| normalize_snippet_trigger(&s.trigger) == normalized)
    {
        existing.trigger = trigger.trim().to_owned();
        existing.replacement = replacement.to_owned();
        existing.enabled = true;
        existing.match_mode = mode;
    } else {
        let snippet = if inline {
            VoiceSnippet::inline(trigger.trim(), replacement)
        } else {
            VoiceSnippet::new(trigger.trim(), replacement)
        };
        config.snippets.push(snippet);
    }

    match settings.save(&config) {
        Ok(()) => {
            // Privacy-safe: print trigger & mode only, never echo replacement payload.
            let mode_label = if inline { "inline" } else { "exact" };
            println!("Saved {APP_NAME} voice snippet trigger '{normalized}' (mode: {mode_label}).");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_list_snippets() -> ExitCode {
    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    if config.snippets.is_empty() {
        println!("No {APP_NAME} voice snippets configured.");
        return ExitCode::SUCCESS;
    }

    println!(
        "{APP_NAME} voice snippets ({} total; payloads hidden):",
        config.snippets.len()
    );
    for snippet in &config.snippets {
        let mode_label = match snippet.match_mode {
            SnippetMatchMode::ExactUtterance => "exact",
            SnippetMatchMode::InlinePhrase => "inline",
        };
        let state_label = if snippet.enabled {
            "enabled"
        } else {
            "disabled"
        };
        println!("  - {} [{}, {}]", snippet.trigger, mode_label, state_label);
    }
    ExitCode::SUCCESS
}

fn run_remove_snippet(trigger: &str) -> ExitCode {
    let normalized = normalize_snippet_trigger(trigger);
    if normalized.is_empty() {
        eprintln!("Snippet trigger cannot be empty.");
        return ExitCode::FAILURE;
    }

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to locate settings file: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut config = match settings.load() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load settings: {err}");
            return ExitCode::FAILURE;
        }
    };

    let before = config.snippets.len();
    config
        .snippets
        .retain(|s| normalize_snippet_trigger(&s.trigger) != normalized);

    if config.snippets.len() == before {
        eprintln!("No voice snippet found matching trigger '{normalized}'.");
        return ExitCode::FAILURE;
    }

    match settings.save(&config) {
        Ok(()) => {
            println!("Removed {APP_NAME} voice snippet trigger '{normalized}'.");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to save settings: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_score_wer(manifest_path: &str) -> ExitCode {
    let raw = match std::fs::read_to_string(manifest_path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to read WER manifest '{manifest_path}': {err}");
            return ExitCode::FAILURE;
        }
    };
    let pairs: Vec<yap_core::wer::WerClipPair> = match serde_json::from_str(&raw) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("Invalid WER manifest JSON: {err}");
            return ExitCode::FAILURE;
        }
    };
    let summary = yap_core::wer::evaluate_corpus(&pairs);
    match serde_json::to_string_pretty(&summary) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("Failed to serialize WER summary: {err}");
            return ExitCode::FAILURE;
        }
    }
    if summary.meets_target == Some(false) {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn run_health_check() -> ExitCode {
    let report = commands::build_health_report(None);
    match serde_json::to_string_pretty(&report) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("Failed to serialize health report: {err}");
            return ExitCode::FAILURE;
        }
    }
    if report.status == yap_core::security::ComponentStatus::Unavailable {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn run_tray_daemon(bench_idle: bool, open_settings: bool, open_onboarding: bool) -> ExitCode {
    if is_current_process_elevated() {
        eprintln!(
            "[yap] warning=running_as_administrator hint=\"For best security and compatibility, run {APP_NAME} from a normal (non-Administrator) PowerShell window.\""
        );
    }

    let settings = match SettingsStore::default_location() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("[yap] settings_init_error={err}");
            return ExitCode::FAILURE;
        }
    };
    let config = settings.load().unwrap_or_default();

    let history = match SqliteHistoryStore::open_default() {
        Ok(h) => h,
        Err(err) => {
            eprintln!("[yap] history_init_error={err}");
            return ExitCode::FAILURE;
        }
    };
    history.set_enabled(config.history_enabled);

    let http_client = match build_http_client() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[yap] http_client_init_error={err}");
            return ExitCode::FAILURE;
        }
    };

    let quitting = Arc::new(AtomicBool::new(false));
    let quitting_for_run = Arc::clone(&quitting);

    // Keep the dictation engine alive for the full lifetime of the tray daemon.
    let engine_slot: Arc<RwLock<Option<DictationEngine>>> = Arc::new(RwLock::new(None));
    let engine_slot_setup = Arc::clone(&engine_slot);
    let engine_slot_exit = Arc::clone(&engine_slot);

    let app = match tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::list_microphones,
            commands::start_mic_test,
            commands::stop_mic_test,
            commands::begin_hotkey_capture,
            commands::cancel_hotkey_capture,
            commands::set_hotkey_preset,
            commands::update_talk_settings,
            commands::preview_notch,
            commands::set_vibe,
            commands::set_app_vibe,
            commands::remove_app_vibe,
            commands::add_dictionary_word,
            commands::remove_dictionary_word,
            commands::update_dictionary_word,
            commands::import_dictionary_words,
            commands::set_indian_names_enabled,
            commands::add_snippet,
            commands::toggle_snippet,
            commands::remove_snippet,
            commands::update_snippet,
            commands::import_snippets,
            commands::get_insights,
            commands::search_history,
            commands::paste_history_entry,
            commands::undo_last_dictation,
            commands::delete_history_entry,
            commands::clear_history,
            commands::set_history_enabled,
            commands::save_and_test_api_key,
            commands::test_stored_api_key,
            commands::delete_api_key,
            commands::update_advanced_settings,
            commands::update_power_settings,
            commands::complete_onboarding,
            commands::open_settings,
            commands::open_onboarding,
            commands::set_display_name,
            commands::toggle_paused,
            commands::list_local_models,
            commands::download_local_model,
            commands::cancel_local_model_download,
            commands::delete_local_model,
            commands::set_engine_mode,
            commands::get_local_worker_status,
            commands::get_health_status,
            commands::get_feature_flags,
            commands::check_for_updates,
            commands::get_mac_permissions,
            commands::open_mac_permission_settings,
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let app_handle = app.handle();
            let (menu, handles) = build_tray_menu(app_handle, &config, false)?;
            let tray_handles = Arc::new(handles);

            let active_hotkey_display = config.hold_shortcut.display_name();
            let onboarding_completed = config.onboarding_completed;
            let runtime_state = Arc::new(AppRuntimeState::new(
                config,
                settings,
                history,
                Arc::clone(&tray_handles),
                http_client,
            ));
            runtime_state.set_app_handle(app_handle.clone());
            app.manage(Arc::clone(&runtime_state));

            let state_for_menu = Arc::clone(&runtime_state);
            let state_for_click = Arc::clone(&runtime_state);
            let quitting_for_menu = Arc::clone(&quitting);

            TrayIconBuilder::with_id("yap-tray")
                .icon(build_tray_icon())
                .tooltip(TRAY_TOOLTIP)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(move |tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } = event
                    {
                        if let Err(err) =
                            open_settings_window(tray.app_handle(), &state_for_click, Some("home"))
                        {
                            eprintln!("[yap] open_settings_error={err}");
                        }
                    }
                })
                .on_menu_event(move |app, event| {
                    let id = event.id().as_ref();
                    if id == ID_QUIT {
                        quitting_for_menu.store(true, Ordering::Release);
                        app.exit(0);
                    } else if id == ID_PAUSE_RESUME {
                        let paused = state_for_menu.toggle_paused();
                        eprintln!("[yap] paused={paused}");
                    } else if id == ID_PASTE_AGAIN {
                        state_for_menu.paste_last_dictation();
                    } else if id == ID_ADD_CLIPBOARD_WORD {
                        state_for_menu.add_clipboard_word_to_dictionary();
                    } else if id == ID_HISTORY {
                        if let Err(err) = open_settings_window(app, &state_for_menu, Some("history"))
                        {
                            eprintln!("[yap] open_history_error={err}");
                        }
                    } else if id == ID_SETTINGS {
                        if let Err(err) = open_settings_window(app, &state_for_menu, Some("talk")) {
                            eprintln!("[yap] open_settings_error={err}");
                        }
                    } else if id == ID_PREVIEW_NOTCH {
                        state_for_menu.preview_notch();
                    } else if let Some(model_id) = stt_model_from_menu_id(id) {
                        state_for_menu.set_stt_model(model_id);
                    } else if let Some(style) = overlay_style_from_menu_id(id) {
                        state_for_menu.set_overlay_style(style);
                    } else if let Some(preset) = hotkey_preset_from_menu_id(id) {
                        state_for_menu.set_hold_shortcut(preset.binding());
                    } else if let Some(vibe) = vibe_from_menu_id(id) {
                        state_for_menu.set_vibe(vibe);
                        eprintln!("[yap] vibe={vibe:?}");
                    } else if let Some(language) = language_from_menu_id(id) {
                        state_for_menu.set_language(language);
                        eprintln!("[yap] language={language:?}");
                    }
                })
                .build(app)?;

            match DictationEngine::start(Arc::clone(&runtime_state)) {
                Ok(engine) => {
                    if let Ok(mut guard) = engine_slot_setup.write() {
                        *guard = Some(engine);
                    }
                    eprintln!(
                        "[yap] daemon_started app={APP_NAME} hotkey=\"{active_hotkey_display}\" bench_idle={bench_idle}"
                    );
                }
                Err(err) => {
                    eprintln!("[yap] dictation_engine_start_error={err}");
                    tray_handles.set_status("Hook Error");
                }
            }

            // Strictly zero WebView2 windows during `--bench-idle` or normal post-onboarding startup!
            if !bench_idle {
                let needs_first_run_onboarding = !onboarding_completed
                    && PlatformSecretStore::new()
                        .get_secret(GROQ_API_KEY_SECRET_NAME)
                        .ok()
                        .flatten()
                        .is_none_or(|k| k.trim().is_empty());

                if open_onboarding || needs_first_run_onboarding {
                    if let Err(err) = open_onboarding_window(app_handle, &runtime_state) {
                        eprintln!("[yap] open_onboarding_error={err}");
                    }
                } else if open_settings {
                    if let Err(err) = open_settings_window(app_handle, &runtime_state, Some("home"))
                    {
                        eprintln!("[yap] open_settings_error={err}");
                    }
                }
            }

            Ok(())
        })
        .build(tauri::generate_context!())
    {
        Ok(app) => app,
        Err(err) => {
            eprintln!("[yap] tauri_build_error={err}");
            return ExitCode::FAILURE;
        }
    };

    app.run(move |_app_handle, event| match event {
        RunEvent::ExitRequested { api, .. } => {
            // Keep the tray-only daemon alive even when transient UI windows close/destroy.
            if !quitting_for_run.load(Ordering::Acquire) {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            if let Ok(mut guard) = engine_slot_exit.write() {
                *guard = None;
            }
            if let Some(state) = _app_handle.try_state::<Arc<AppRuntimeState>>() {
                state.shutdown_local_worker();
            }
        }
        _ => {}
    });

    ExitCode::SUCCESS
}
