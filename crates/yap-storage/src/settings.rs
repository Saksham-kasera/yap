//! JSON settings persistence in `%APPDATA%\Yap\config.json`.
//!
//! Privacy invariant: API keys and secrets are NEVER written to `config.json`.
//! All secrets live strictly in Windows Credential Manager.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use yap_core::config::AppConfig;
use yap_core::identity::CONFIG_DIR_NAME;
use yap_core::traits::YapError;

const CONFIG_FILENAME: &str = "config.json";

/// Resolves Yap's per-user configuration and local data directory (`%APPDATA%\Yap`).
pub fn app_data_dir() -> Result<PathBuf, YapError> {
    if let Some(appdata) = env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(appdata).join(CONFIG_DIR_NAME));
    }
    if let Some(profile) = env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(profile)
            .join("AppData")
            .join("Roaming")
            .join(CONFIG_DIR_NAME));
    }
    Err(YapError::StorageError(
        "Unable to resolve %APPDATA% or %USERPROFILE% directory".into(),
    ))
}

/// JSON file store for non-secret `AppConfig`.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    /// Creates a `SettingsStore` pointing to `%APPDATA%\Yap\config.json`.
    pub fn default_location() -> Result<Self, YapError> {
        Ok(Self {
            path: app_data_dir()?.join(CONFIG_FILENAME),
        })
    }

    /// Creates a `SettingsStore` backed by an explicit file path.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Returns the path to `config.json`.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads `AppConfig` from disk, returning `AppConfig::default()` if the file does not exist.
    pub fn load(&self) -> Result<AppConfig, YapError> {
        if !self.path.exists() {
            return Ok(AppConfig::default());
        }
        let raw = fs::read_to_string(&self.path)
            .map_err(|e| YapError::StorageError(format!("Failed to read settings file: {e}")))?;
        serde_json::from_str::<AppConfig>(&raw)
            .map_err(|e| YapError::ConfigError(format!("Failed to parse settings JSON: {e}")))
    }

    /// Atomically saves `AppConfig` as pretty-printed JSON (never stores API keys).
    pub fn save(&self, config: &AppConfig) -> Result<(), YapError> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    YapError::StorageError(format!("Failed to create settings directory: {e}"))
                })?;
            }
        }

        let json = serde_json::to_string_pretty(config)
            .map_err(|e| YapError::StorageError(format!("Failed to serialize settings: {e}")))?;

        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, json.as_bytes()).map_err(|e| {
            YapError::StorageError(format!("Failed to write temporary settings file: {e}"))
        })?;

        // On Windows, `fs::rename` fails if the destination already exists in some cases;
        // remove existing file first if rename reports AlreadyExists/PermissionDenied.
        if let Err(rename_err) = fs::rename(&tmp_path, &self.path) {
            if self.path.exists() {
                let _ = fs::remove_file(&self.path);
                fs::rename(&tmp_path, &self.path).map_err(|e| {
                    let _ = fs::remove_file(&tmp_path);
                    YapError::StorageError(format!("Failed to replace settings file: {e}"))
                })?;
            } else {
                let _ = fs::remove_file(&tmp_path);
                return Err(YapError::StorageError(format!(
                    "Failed to commit settings file: {rename_err}"
                )));
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use yap_core::config::{DictionaryEntry, LanguageMode, OverlayStyle, VibePreset};
    use yap_core::snippets::VoiceSnippet;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempConfigDir(PathBuf);

    impl TempConfigDir {
        fn new(label: &str) -> Self {
            let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!(
                "yap_settings_test_{}_{}_{}",
                std::process::id(),
                label,
                n
            ));
            Self(dir)
        }

        fn config_path(&self) -> PathBuf {
            self.0.join(CONFIG_FILENAME)
        }
    }

    impl Drop for TempConfigDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_file_returns_safe_defaults() {
        let dir = TempConfigDir::new("defaults");
        let store = SettingsStore::new(dir.config_path());
        let cfg = store.load().unwrap();

        assert_eq!(cfg, AppConfig::default());
        assert!(
            !cfg.uia_context_enabled,
            "UIA context MUST be OFF by default"
        );
        assert!(cfg.history_enabled);
        assert_eq!(cfg.vibe, VibePreset::Clean);
        assert_eq!(cfg.overlay_style, OverlayStyle::DynamicNotch);
    }

    #[test]
    fn save_and_reload_round_trip_and_no_secret_fields() {
        let dir = TempConfigDir::new("roundtrip");
        let store = SettingsStore::new(dir.config_path());

        let mut cfg = AppConfig {
            language: LanguageMode::HinglishToEnglish,
            vibe: VibePreset::Formal,
            ..AppConfig::default()
        };
        cfg.per_app_vibes
            .insert("windowsterminal.exe".to_owned(), VibePreset::Raw);
        cfg.dictionary.push(DictionaryEntry {
            term: "HushFlow".to_owned(),
            phonetic_hint: Some("hush flow".to_owned()),
        });
        cfg.snippets
            .push(VoiceSnippet::new("my email", "student@example.edu"));

        store.save(&cfg).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded, cfg);

        // Overwrite works cleanly on Windows
        let mut updated = cfg.clone();
        updated.vibe = VibePreset::Casual;
        store.save(&updated).unwrap();
        assert_eq!(store.load().unwrap().vibe, VibePreset::Casual);

        // Verify persisted JSON contains zero secret/API-key fields
        let raw_json = fs::read_to_string(store.path()).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw_json).unwrap();
        let obj = parsed.as_object().expect("config JSON must be an object");
        for key in obj.keys() {
            let lower = key.to_ascii_lowercase();
            assert!(!lower.contains("api_key"), "secret field leaked: {key}");
            assert!(!lower.contains("secret"), "secret field leaked: {key}");
            assert!(!lower.contains("password"), "secret field leaked: {key}");
            assert!(!lower.contains("token"), "secret field leaked: {key}");
        }
    }
}
