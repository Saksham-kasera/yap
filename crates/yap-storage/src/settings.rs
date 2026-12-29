//! JSON settings persistence in `%APPDATA%\Yap\config.json` (Windows),
//! `~/Library/Application Support/Yap/config.json` (macOS), or `$XDG_CONFIG_HOME/Yap/config.json`.
//!
//! Privacy invariant: API keys and secrets are NEVER written to `config.json`.
//! All secrets live strictly in the OS keychain / Windows Credential Manager.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use yap_core::config::AppConfig;
use yap_core::identity::CONFIG_DIR_NAME;
use yap_core::traits::YapError;

const CONFIG_FILENAME: &str = "config.json";

/// Pure testable resolver for Yap's per-user configuration directory across platforms.
pub fn resolve_app_data_dir(
    is_windows: bool,
    is_macos: bool,
    appdata: Option<&OsStr>,
    userprofile: Option<&OsStr>,
    home: Option<&OsStr>,
    xdg_config_home: Option<&OsStr>,
) -> Result<PathBuf, YapError> {
    fn non_empty(v: Option<&OsStr>) -> Option<&OsStr> {
        v.filter(|s| !s.is_empty())
    }

    if is_windows {
        if let Some(dir) = non_empty(appdata) {
            return Ok(PathBuf::from(dir).join(CONFIG_DIR_NAME));
        }
        if let Some(profile) = non_empty(userprofile) {
            return Ok(PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join(CONFIG_DIR_NAME));
        }
        return Err(YapError::StorageError(
            "Unable to resolve %APPDATA% or %USERPROFILE% directory".into(),
        ));
    }

    if is_macos {
        if let Some(home_dir) = non_empty(home) {
            return Ok(PathBuf::from(home_dir)
                .join("Library")
                .join("Application Support")
                .join(CONFIG_DIR_NAME));
        }
        return Err(YapError::StorageError(
            "Unable to resolve $HOME directory for Application Support".into(),
        ));
    }

    if let Some(xdg) = non_empty(xdg_config_home) {
        return Ok(PathBuf::from(xdg).join(CONFIG_DIR_NAME));
    }
    if let Some(home_dir) = non_empty(home) {
        return Ok(PathBuf::from(home_dir)
            .join(".config")
            .join(CONFIG_DIR_NAME));
    }
    Err(YapError::StorageError(
        "Unable to resolve $XDG_CONFIG_HOME or $HOME directory".into(),
    ))
}

/// Resolves Yap's per-user configuration and local data directory.
pub fn app_data_dir() -> Result<PathBuf, YapError> {
    let appdata = env::var_os("APPDATA");
    let userprofile = env::var_os("USERPROFILE");
    let home = env::var_os("HOME");
    let xdg_config = env::var_os("XDG_CONFIG_HOME");
    resolve_app_data_dir(
        cfg!(windows),
        cfg!(target_os = "macos"),
        appdata.as_deref(),
        userprofile.as_deref(),
        home.as_deref(),
        xdg_config.as_deref(),
    )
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

    #[test]
    fn resolves_platform_app_data_dirs_correctly() {
        let win = resolve_app_data_dir(
            true,
            false,
            Some(OsStr::new("C:\\Users\\Ada\\AppData\\Roaming")),
            Some(OsStr::new("C:\\Users\\Ada")),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            win,
            PathBuf::from("C:\\Users\\Ada\\AppData\\Roaming").join(CONFIG_DIR_NAME)
        );

        let win_fallback = resolve_app_data_dir(
            true,
            false,
            None,
            Some(OsStr::new("C:\\Users\\Ada")),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            win_fallback,
            PathBuf::from("C:\\Users\\Ada")
                .join("AppData")
                .join("Roaming")
                .join(CONFIG_DIR_NAME)
        );

        let mac = resolve_app_data_dir(
            false,
            true,
            None,
            None,
            Some(OsStr::new("/Users/ada")),
            None,
        )
        .unwrap();
        assert_eq!(
            mac,
            PathBuf::from("/Users/ada")
                .join("Library")
                .join("Application Support")
                .join(CONFIG_DIR_NAME)
        );
        assert!(resolve_app_data_dir(false, true, None, None, Some(OsStr::new("")), None).is_err());

        let linux = resolve_app_data_dir(
            false,
            false,
            None,
            None,
            Some(OsStr::new("/home/ada")),
            Some(OsStr::new("/custom/cfg")),
        )
        .unwrap();
        assert_eq!(linux, PathBuf::from("/custom/cfg").join(CONFIG_DIR_NAME));

        let linux_fallback = resolve_app_data_dir(
            false,
            false,
            None,
            None,
            Some(OsStr::new("/home/ada")),
            None,
        )
        .unwrap();
        assert_eq!(
            linux_fallback,
            PathBuf::from("/home/ada")
                .join(".config")
                .join(CONFIG_DIR_NAME)
        );
    }
}
