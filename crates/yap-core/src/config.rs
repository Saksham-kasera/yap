//! Application configuration, language/vibe modes, semantic versioning, and URL/draft validation.
//!
//! Privacy invariant: `AppConfig` NEVER stores API keys or credentials. All secrets
//! live exclusively in Windows Credential Manager via `yap_core::traits::SecretStore`.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::identity::{DEFAULT_GROQ_BASE_URL, DEFAULT_LLM_MODEL, DEFAULT_STT_MODEL};
use crate::shortcut::{ShortcutBinding, ShortcutConfiguration, ShortcutModifiers};
use crate::snippets::VoiceSnippet;
use crate::traits::YapError;

/// Dictation language and script mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LanguageMode {
    /// Detect spoken language automatically.
    #[default]
    Auto,
    /// English dictation.
    English,
    /// Hindi rendered in Devanagari script.
    HindiDevanagari,
    /// Mixed Hindi + English rendered naturally in Roman script.
    HinglishRoman,
    /// Speak naturally in Hinglish and output clean, idiomatic English.
    HinglishToEnglish,
}

impl LanguageMode {
    /// Returns the ISO-639-1 language hint to pass to STT when deterministic,
    /// or `None` when auto-detection works better (including code-mixed Hinglish).
    #[must_use]
    pub const fn stt_language_hint(self) -> Option<&'static str> {
        match self {
            Self::Auto | Self::HinglishRoman | Self::HinglishToEnglish => None,
            Self::English => Some("en"),
            Self::HindiDevanagari => Some("hi"),
        }
    }

    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::English => "English",
            Self::HindiDevanagari => "Hindi (Devanagari)",
            Self::HinglishRoman => "Hinglish (Roman)",
            Self::HinglishToEnglish => "Hinglish -> English",
        }
    }
}

/// Output polish / tone preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VibePreset {
    /// Verbatim STT output (no LLM cleanup unless required by translation/HinglishToEnglish).
    Raw,
    /// Natural, punctuated, filler-free cleanup.
    #[default]
    Clean,
    /// Relaxed, conversational tone for chat apps.
    Casual,
    /// Polished, professional tone for emails and documents.
    Formal,
}

impl VibePreset {
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Raw => "Raw",
            Self::Clean => "Clean",
            Self::Casual => "Casual",
            Self::Formal => "Formal",
        }
    }

    #[must_use]
    pub const fn uses_llm_cleanup(self) -> bool {
        !matches!(self, Self::Raw)
    }
}

/// Floating native overlay presentation style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlayStyle {
    /// Animated dynamic notch at the top-center of the active monitor.
    #[default]
    DynamicNotch,
    /// Floating pill near the bottom of the active monitor work area.
    BottomPill,
}

/// UI theme preference for Settings and Onboarding windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// Cloud STT audio upload container format (always encoded strictly in RAM).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioUploadFormat {
    #[default]
    Wav,
    Flac,
}

/// Speech-to-text execution mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EngineMode {
    #[default]
    Cloud,
    Local,
    AutoFallback,
}

/// Custom user vocabulary entry (names, CSE jargon, preferred Hinglish spellings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub term: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonetic_hint: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_local_idle_timeout_secs() -> u64 {
    300
}

/// Persisted user configuration (stored as JSON in `%APPDATA%\Yap\config.json`).
///
/// Never add API keys or secrets to this struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub engine: EngineMode,
    pub language: LanguageMode,
    /// Optional target output language for translation (e.g. `"English"`, `"Spanish"`).
    pub output_language: Option<String>,
    pub vibe: VibePreset,
    /// Per-application vibe overrides keyed by lowercase executable name (e.g. `"windowsterminal.exe"`).
    pub per_app_vibes: BTreeMap<String, VibePreset>,
    pub overlay_style: OverlayStyle,
    pub audio_upload_format: AudioUploadFormat,
    pub stt_base_url: String,
    pub stt_model: String,
    pub llm_base_url: String,
    pub llm_model: String,
    pub llm_fallback_model: Option<String>,
    pub custom_cleanup_prompt: Option<String>,
    pub stt_timeout_secs: u64,
    pub llm_timeout_secs: u64,
    pub selected_microphone: Option<String>,
    pub history_enabled: bool,
    pub history_retention_days: Option<u32>,
    /// Phase 6 opt-in UI Automation context capture — MUST ship strictly OFF by default.
    pub uia_context_enabled: bool,
    pub sound_feedback_enabled: bool,
    pub dictionary: Vec<DictionaryEntry>,
    /// Enables bundled local phonetic Indian-names matching during LLM cleanup (default `true`).
    #[serde(default = "default_true")]
    pub indian_names_lexicon_enabled: bool,
    #[serde(default)]
    pub snippets: Vec<VoiceSnippet>,
    #[serde(default = "ShortcutBinding::default_hold")]
    pub hold_shortcut: ShortcutBinding,
    #[serde(default = "ShortcutBinding::default_toggle")]
    pub toggle_shortcut: ShortcutBinding,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_model_id: Option<String>,
    #[serde(default = "default_local_idle_timeout_secs")]
    pub local_idle_timeout_secs: u64,
    /// Enables Phase 6 Edit Mode (transform selected text via spoken command; default `true`).
    #[serde(default = "default_true")]
    pub edit_mode_enabled: bool,
    /// Enables Phase 6 Voice Routing (`"type in Terminal, ..."` / `"search ... on Google"`; default `true`).
    #[serde(default = "default_true")]
    pub voice_routing_enabled: bool,
    /// Phase 6 opt-in original-field insertion (return focus to starting window if focus changed; default `false`).
    #[serde(default)]
    pub original_field_insertion_enabled: bool,
    /// Phase 7 feature flags (remote flags may restrict features, never force-enable opt-in privacy toggles).
    #[serde(default)]
    pub feature_flags: crate::security::FeatureFlags,
    /// Optional Cloudflare Workers backend base URL (non-secret; never stores tokens or API keys).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_base_url: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            engine: EngineMode::Cloud,
            language: LanguageMode::Auto,
            output_language: None,
            vibe: VibePreset::Clean,
            per_app_vibes: BTreeMap::new(),
            overlay_style: OverlayStyle::DynamicNotch,
            audio_upload_format: AudioUploadFormat::Wav,
            stt_base_url: DEFAULT_GROQ_BASE_URL.to_owned(),
            stt_model: DEFAULT_STT_MODEL.to_owned(),
            llm_base_url: DEFAULT_GROQ_BASE_URL.to_owned(),
            llm_model: DEFAULT_LLM_MODEL.to_owned(),
            llm_fallback_model: None,
            custom_cleanup_prompt: None,
            stt_timeout_secs: 20,
            llm_timeout_secs: 20,
            selected_microphone: None,
            history_enabled: true,
            history_retention_days: Some(30),
            uia_context_enabled: false,
            sound_feedback_enabled: false,
            dictionary: Vec::new(),
            indian_names_lexicon_enabled: true,
            snippets: Vec::new(),
            hold_shortcut: ShortcutBinding::default_hold(),
            toggle_shortcut: ShortcutBinding::default_toggle(),
            theme: ThemeMode::System,
            onboarding_completed: false,
            display_name: None,
            local_model_id: None,
            local_idle_timeout_secs: default_local_idle_timeout_secs(),
            edit_mode_enabled: true,
            voice_routing_enabled: true,
            original_field_insertion_enabled: false,
            feature_flags: crate::security::FeatureFlags::default(),
            backend_base_url: None,
        }
    }
}

impl AppConfig {
    /// Resolves the active `VibePreset` for a given foreground executable name (case-insensitive).
    #[must_use]
    pub fn effective_vibe_for_app(&self, process_name: Option<&str>) -> VibePreset {
        let Some(name) = process_name.map(str::trim).filter(|s| !s.is_empty()) else {
            return self.vibe;
        };
        let lowered = name.to_ascii_lowercase();
        if let Some(&vibe) = self.per_app_vibes.get(&lowered) {
            return vibe;
        }
        // Also support lookup without `.exe` suffix if stored that way.
        if let Some(stem) = lowered.strip_suffix(".exe") {
            if let Some(&vibe) = self.per_app_vibes.get(stem) {
                return vibe;
            }
        }
        self.vibe
    }

    /// Returns true if LLM post-processing should run for this dictation.
    #[must_use]
    pub fn should_run_cleanup(&self, process_name: Option<&str>) -> bool {
        self.effective_vibe_for_app(process_name).uses_llm_cleanup()
            || self.language == LanguageMode::HinglishToEnglish
            || self
                .output_language
                .as_deref()
                .is_some_and(|lang| !lang.trim().is_empty())
    }

    /// Builds the live `ShortcutConfiguration` from the configured hold and toggle shortcuts.
    #[must_use]
    pub fn shortcut_configuration(&self) -> ShortcutConfiguration {
        ShortcutConfiguration {
            hold: self.hold_shortcut.normalized_for_storage_migration(),
            toggle: self.toggle_shortcut.normalized_for_storage_migration(),
            copy_again: ShortcutBinding::disabled(),
            permitted_additional_exact_match_modifiers: ShortcutModifiers::EMPTY,
        }
    }
}

/// Validates and normalizes an OpenAI-compatible API base URL.
///
/// Transport security policy:
/// - `https://` is required for all non-loopback hosts.
/// - `http://` is allowed ONLY for explicit loopback hosts (`localhost`, `127.0.0.1`, `[::1]`).
pub fn normalize_base_url(raw: &str) -> Result<String, YapError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(YapError::InvalidBaseUrl("Base URL cannot be empty".into()));
    }
    if trimmed.chars().any(char::is_whitespace) || trimmed.chars().any(char::is_control) {
        return Err(YapError::InvalidBaseUrl(
            "Base URL must not contain whitespace or control characters".into(),
        ));
    }

    let (scheme, rest) = trimmed.split_once("://").ok_or_else(|| {
        YapError::InvalidBaseUrl(
            "Base URL must start with https:// (or http:// for localhost)".into(),
        )
    })?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "https" && scheme_lower != "http" {
        return Err(YapError::InvalidBaseUrl(
            "Base URL scheme must be https or http".into(),
        ));
    }

    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() {
        return Err(YapError::InvalidBaseUrl(
            "Base URL is missing a host".into(),
        ));
    }
    if authority.contains('@') {
        return Err(YapError::InvalidBaseUrl(
            "Base URL must not include embedded credentials".into(),
        ));
    }

    let host = extract_host_from_authority(authority)?;
    if scheme_lower == "http" && !is_loopback_host(&host) {
        return Err(YapError::InvalidBaseUrl(
            "HTTPS is required for remote API base URLs (http:// is only allowed for localhost / 127.0.0.1 / [::1])".into(),
        ));
    }

    let normalized_path = rest.trim_end_matches('/');
    Ok(format!("{scheme_lower}://{normalized_path}"))
}

/// Validates an API base URL without modifying it beyond checking transport & syntax rules.
pub fn validate_base_url(raw: &str) -> Result<(), YapError> {
    normalize_base_url(raw).map(|_| ())
}

fn extract_host_from_authority(authority: &str) -> Result<String, YapError> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, remainder)) = after_open.split_once(']') else {
            return Err(YapError::InvalidBaseUrl(
                "Malformed IPv6 host in base URL".into(),
            ));
        };
        if ipv6.is_empty() {
            return Err(YapError::InvalidBaseUrl(
                "Empty IPv6 host in base URL".into(),
            ));
        }
        if !remainder.is_empty() {
            let port_str = remainder.strip_prefix(':').ok_or_else(|| {
                YapError::InvalidBaseUrl("Invalid characters after IPv6 host".into())
            })?;
            validate_port(port_str)?;
        }
        return Ok(format!("[{}]", ipv6.to_ascii_lowercase()));
    }

    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host.is_empty() {
        return Err(YapError::InvalidBaseUrl(
            "Base URL is missing a host".into(),
        ));
    }
    if let Some(port_str) = port {
        validate_port(port_str)?;
    }
    Ok(host.to_ascii_lowercase())
}

fn validate_port(port_str: &str) -> Result<u16, YapError> {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(YapError::InvalidBaseUrl("Invalid port in base URL".into()));
    }
    port_str
        .parse::<u16>()
        .ok()
        .filter(|&p| p > 0)
        .ok_or_else(|| YapError::InvalidBaseUrl("Port out of valid range (1-65535)".into()))
}

#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    matches!(lower.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "::1")
}

/// Validation draft for API configuration changes before committing to storage/Credential Manager.
///
/// Mirrors `APIConfigurationDraft` from `reference/`. Never logs the API key in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiConfigurationDraft {
    pub api_key: String,
    pub base_url: String,
    pub stt_model: String,
    pub llm_model: String,
}

impl fmt::Debug for ApiConfigurationDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiConfigurationDraft")
            .field("api_key", &"[REDACTED]")
            .field("base_url", &self.base_url)
            .field("stt_model", &self.stt_model)
            .field("llm_model", &self.llm_model)
            .finish()
    }
}

/// Validation result for an `ApiConfigurationDraft`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedApiConfiguration {
    pub normalized_base_url: String,
    pub stt_model: String,
    pub llm_model: String,
}

impl ApiConfigurationDraft {
    /// Checks whether the draft differs meaningfully from a persisted configuration snapshot.
    #[must_use]
    pub fn has_changes(&self, saved_base_url: &str, saved_key_present: bool) -> bool {
        let key_entered = !self.api_key.trim().is_empty();
        let normalized_draft =
            normalize_base_url(&self.base_url).unwrap_or_else(|_| self.base_url.trim().to_owned());
        let normalized_saved =
            normalize_base_url(saved_base_url).unwrap_or_else(|_| saved_base_url.trim().to_owned());
        key_entered || !saved_key_present || normalized_draft != normalized_saved
    }

    /// Validates all fields without mutating saved state.
    pub fn validate(&self, require_api_key: bool) -> Result<ValidatedApiConfiguration, YapError> {
        if require_api_key && self.api_key.trim().is_empty() {
            return Err(YapError::MissingApiKey);
        }
        let normalized_base_url = normalize_base_url(&self.base_url)?;
        let stt_model = self.stt_model.trim();
        if stt_model.is_empty() {
            return Err(YapError::ConfigError("STT model ID cannot be empty".into()));
        }
        let llm_model = self.llm_model.trim();
        if llm_model.is_empty() {
            return Err(YapError::ConfigError("LLM model ID cannot be empty".into()));
        }
        Ok(ValidatedApiConfiguration {
            normalized_base_url,
            stt_model: stt_model.to_owned(),
            llm_model: llm_model.to_owned(),
        })
    }
}

/// Parsed semantic version supporting optional leading `v` and prerelease tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<String>,
}

impl SemanticVersion {
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        // Strip build metadata (+...)
        let without_build = without_v.split('+').next().unwrap_or(without_v);
        let (core, prerelease_str) = match without_build.split_once('-') {
            Some((c, pre)) => (c, Some(pre)),
            None => (without_build, None),
        };

        let parts: Vec<&str> = core.split('.').collect();
        if parts.len() != 3 {
            return None;
        }
        let parse_num = |s: &str| -> Option<u64> {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            s.parse().ok()
        };
        let major = parse_num(parts[0])?;
        let minor = parse_num(parts[1])?;
        let patch = parse_num(parts[2])?;

        let prerelease = match prerelease_str {
            Some(pre) => {
                if pre.is_empty() {
                    return None;
                }
                let ids: Vec<String> = pre.split('.').map(ToOwned::to_owned).collect();
                if ids.iter().any(String::is_empty) {
                    return None;
                }
                ids
            }
            None => Vec::new(),
        };

        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }
}

impl Ord for SemanticVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(
                || match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    (false, false) => {
                        for (a, b) in self.prerelease.iter().zip(other.prerelease.iter()) {
                            let cmp = match (a.parse::<u64>(), b.parse::<u64>()) {
                                (Ok(na), Ok(nb)) => na.cmp(&nb),
                                (Ok(_), Err(_)) => Ordering::Less,
                                (Err(_), Ok(_)) => Ordering::Greater,
                                (Err(_), Err(_)) => a.cmp(b),
                            };
                            if cmp != Ordering::Equal {
                                return cmp;
                            }
                        }
                        self.prerelease.len().cmp(&other.prerelease.len())
                    }
                },
            )
    }
}

impl PartialOrd for SemanticVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SemanticVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.prerelease.is_empty() {
            write!(f, "-{}", self.prerelease.join("."))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_privacy_and_vibe_rules() {
        let mut cfg = AppConfig::default();
        assert!(
            !cfg.uia_context_enabled,
            "UIA context must ship OFF by default"
        );
        assert!(
            !cfg.sound_feedback_enabled,
            "Sound feedback must ship OFF by default"
        );
        assert_eq!(cfg.overlay_style, OverlayStyle::DynamicNotch);
        assert_eq!(cfg.vibe, VibePreset::Clean);
        assert!(cfg.should_run_cleanup(None));

        cfg.per_app_vibes
            .insert("windowsterminal.exe".into(), VibePreset::Raw);
        assert_eq!(
            cfg.effective_vibe_for_app(Some("WindowsTerminal.exe")),
            VibePreset::Raw
        );
        assert!(!cfg.should_run_cleanup(Some("WindowsTerminal.exe")));

        // HinglishToEnglish requires cleanup even when vibe is Raw
        cfg.language = LanguageMode::HinglishToEnglish;
        assert!(cfg.should_run_cleanup(Some("WindowsTerminal.exe")));

        // Serialized AppConfig must never contain any api_key field
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(!json.contains("api_key"));
    }

    #[test]
    fn app_config_snippets_serde_round_trip() {
        let mut cfg = AppConfig::default();
        cfg.snippets
            .push(VoiceSnippet::new("my email", "me@example.com"));
        cfg.snippets
            .push(VoiceSnippet::inline("my phone", "+91-99999-00000"));

        let json = serde_json::to_string(&cfg).unwrap();
        let decoded: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, cfg);
        assert_eq!(decoded.snippets.len(), 2);
        assert!(decoded.snippets[0].enabled);

        // Missing `snippets` field in older config JSON defaults to empty Vec
        let minimal: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(minimal.snippets.is_empty());
    }

    #[test]
    fn app_config_shortcut_configuration_and_backwards_compatible_serde() {
        // Old config.json without hold_shortcut / toggle_shortcut loads defaults cleanly
        let legacy: AppConfig = serde_json::from_str(r#"{"vibe":"casual"}"#).unwrap();
        assert_eq!(legacy.hold_shortcut, ShortcutBinding::default_hold());
        assert_eq!(legacy.toggle_shortcut, ShortcutBinding::default_toggle());
        assert!(legacy.indian_names_lexicon_enabled);

        let cfg = AppConfig {
            hold_shortcut: crate::shortcut::ShortcutPreset::CtrlSpace.binding(),
            ..AppConfig::default()
        };
        let sc = cfg.shortcut_configuration();
        assert_eq!(
            sc.hold,
            crate::shortcut::ShortcutPreset::CtrlSpace.binding()
        );
        assert_eq!(sc.toggle, ShortcutBinding::default_toggle());
        assert!(sc.copy_again.is_disabled());

        let json = serde_json::to_string(&cfg).unwrap();
        let decoded: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.hold_shortcut, cfg.hold_shortcut);
        assert_eq!(decoded.shortcut_configuration(), sc);
    }

    #[test]
    fn theme_mode_and_onboarding_completed_backwards_compatible_serde() {
        // Legacy config.json missing `theme` and `onboarding_completed` deserializes to defaults.
        let legacy: AppConfig = serde_json::from_str(r#"{"vibe":"clean"}"#).unwrap();
        assert_eq!(legacy.theme, ThemeMode::System);
        assert!(!legacy.onboarding_completed);

        // Every ThemeMode variant + onboarding_completed round-trips cleanly as snake_case.
        for (mode, expected_wire) in [
            (ThemeMode::System, r#""system""#),
            (ThemeMode::Light, r#""light""#),
            (ThemeMode::Dark, r#""dark""#),
        ] {
            let wire = serde_json::to_string(&mode).unwrap();
            assert_eq!(wire, expected_wire);

            let cfg = AppConfig {
                theme: mode,
                onboarding_completed: true,
                display_name: Some("Saksham".into()),
                ..AppConfig::default()
            };
            let json = serde_json::to_string(&cfg).unwrap();
            let decoded: AppConfig = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded.theme, mode);
            assert!(decoded.onboarding_completed);
            assert_eq!(decoded.display_name.as_deref(), Some("Saksham"));
        }
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.display_name, None);
        assert_eq!(legacy.local_model_id, None);
        assert_eq!(legacy.local_idle_timeout_secs, 300);

        for (engine, expected) in [
            (EngineMode::Cloud, r#""cloud""#),
            (EngineMode::Local, r#""local""#),
            (EngineMode::AutoFallback, r#""auto_fallback""#),
        ] {
            assert_eq!(serde_json::to_string(&engine).unwrap(), expected);
            let cfg = AppConfig {
                engine,
                local_model_id: Some("whisper-small-int8".into()),
                local_idle_timeout_secs: 180,
                ..AppConfig::default()
            };
            let decoded: AppConfig =
                serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
            assert_eq!(decoded.engine, engine);
            assert_eq!(
                decoded.local_model_id.as_deref(),
                Some("whisper-small-int8")
            );
            assert_eq!(decoded.local_idle_timeout_secs, 180);
        }
    }

    #[test]
    fn phase_6_power_flags_default_safely_and_round_trip() {
        let fresh = AppConfig::default();
        assert!(!fresh.uia_context_enabled);
        assert!(!fresh.original_field_insertion_enabled);
        assert!(fresh.edit_mode_enabled);
        assert!(fresh.voice_routing_enabled);

        // Legacy config.json missing Phase 6 flags deserializes safely to defaults.
        let legacy: AppConfig = serde_json::from_str(r#"{"vibe":"clean"}"#).unwrap();
        assert!(!legacy.uia_context_enabled);
        assert!(!legacy.original_field_insertion_enabled);
        assert!(legacy.edit_mode_enabled);
        assert!(legacy.voice_routing_enabled);

        let toggled = AppConfig {
            uia_context_enabled: true,
            original_field_insertion_enabled: true,
            edit_mode_enabled: false,
            voice_routing_enabled: false,
            ..AppConfig::default()
        };
        let json = serde_json::to_string(&toggled).unwrap();
        let decoded: AppConfig = serde_json::from_str(&json).unwrap();
        assert!(decoded.uia_context_enabled);
        assert!(decoded.original_field_insertion_enabled);
        assert!(!decoded.edit_mode_enabled);
        assert!(!decoded.voice_routing_enabled);
    }

    #[test]
    fn base_url_transport_security_and_draft_validation() {
        assert_eq!(
            normalize_base_url(" https://api.groq.com/openai/v1/ ").unwrap(),
            "https://api.groq.com/openai/v1"
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:8080/v1/").unwrap(),
            "http://127.0.0.1:8080/v1"
        );
        assert_eq!(
            normalize_base_url("http://localhost:11434/v1").unwrap(),
            "http://localhost:11434/v1"
        );
        assert_eq!(
            normalize_base_url("http://[::1]:8080/v1").unwrap(),
            "http://[::1]:8080/v1"
        );

        // Non-loopback HTTP must be rejected
        assert!(normalize_base_url("http://api.groq.com/openai/v1").is_err());
        assert!(normalize_base_url("http://example.com/v1").is_err());
        assert!(normalize_base_url("ftp://localhost/v1").is_err());
        assert!(normalize_base_url("https://user:pass@api.groq.com/v1").is_err());
        assert!(normalize_base_url("").is_err());

        let draft = ApiConfigurationDraft {
            api_key: "gsk_secret_do_not_log".into(),
            base_url: "https://api.groq.com/openai/v1/".into(),
            stt_model: "whisper-large-v3-turbo".into(),
            llm_model: "openai/gpt-oss-20b".into(),
        };
        assert!(!format!("{draft:?}").contains("gsk_secret_do_not_log"));
        let validated = draft.validate(true).unwrap();
        assert_eq!(
            validated.normalized_base_url,
            "https://api.groq.com/openai/v1"
        );
    }

    #[test]
    fn semantic_version_parsing_and_ordering() {
        assert_eq!(
            SemanticVersion::parse(" v1.2.3 "),
            SemanticVersion::parse("V1.2.3")
        );
        assert_eq!(
            SemanticVersion::parse("1.2.3+build.1"),
            SemanticVersion::parse("1.2.3+build.2")
        );

        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.2.3",
            "1.2.4",
            "1.3.0",
            "2.0.0",
        ];
        let parsed: Vec<SemanticVersion> = ordered
            .iter()
            .map(|s| SemanticVersion::parse(s).expect("valid semver"))
            .collect();
        for pair in parsed.windows(2) {
            assert!(pair[0] < pair[1], "expected {} < {}", pair[0], pair[1]);
        }

        for invalid in ["", "1.2", "1.2.3.4", "one.2.3", "1.2.3-", "1.2.3-alpha..1"] {
            assert_eq!(SemanticVersion::parse(invalid), None);
        }
    }

    #[test]
    fn phase_7_feature_flags_and_backend_url_are_backwards_compatible() {
        let legacy: AppConfig = serde_json::from_str(r#"{"vibe":"clean"}"#).unwrap();
        assert!(!legacy.feature_flags.uia_context_opt_in);
        assert!(legacy.feature_flags.cloud_proxy);
        assert_eq!(legacy.backend_base_url, None);

        let json = serde_json::to_string(&legacy).unwrap();
        assert!(!json.contains("api_key"));
    }
}
