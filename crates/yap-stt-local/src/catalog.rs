//! Verified catalog of downloadable open-licensed `sherpa-onnx` int8 models.
//!
//! Models are NEVER bundled in the base installer (keeping it `< 40 MB`). Users
//! download only the models they want into `%LOCALAPPDATA%\Yap\models\<id>\`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use yap_core::identity::APP_NAME;
use yap_core::traits::YapError;

/// Recognizer architecture used by `yap-local-stt.exe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalModelKind {
    OfflineWhisper,
    OfflineNemoTransducer,
    OnlineTransducer,
}

impl LocalModelKind {
    #[must_use]
    pub const fn as_cli_str(self) -> &'static str {
        match self {
            Self::OfflineWhisper => "offline_whisper",
            Self::OfflineNemoTransducer => "offline_nemo_transducer",
            Self::OnlineTransducer => "online_transducer",
        }
    }

    #[must_use]
    pub fn parse_cli(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "offline_whisper" => Some(Self::OfflineWhisper),
            "offline_nemo_transducer" => Some(Self::OfflineNemoTransducer),
            "online_transducer" => Some(Self::OnlineTransducer),
            _ => None,
        }
    }
}

/// Static metadata for a downloadable local speech recognition model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModelSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub languages_label: &'static str,
    pub license: &'static str,
    pub approx_size_mb: u32,
    pub recommended: bool,
    pub kind: LocalModelKind,
    pub url: &'static str,
    /// Optional pinned SHA-256 checksums (lowercase hex). When empty, the downloaded
    /// archive's SHA-256 digest is computed and stored in `.installed.json` on install.
    pub sha256_allowlist: &'static [&'static str],
    pub expected_files: &'static [&'static str],
}

/// Runtime status returned to Settings / Onboarding UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalModelStatus {
    pub id: String,
    pub name: String,
    pub languages_label: String,
    pub license: String,
    pub approx_size_mb: u32,
    pub recommended: bool,
    pub installed: bool,
    pub disk_bytes: u64,
    pub active: bool,
    pub sha256_verified: bool,
}

/// Resolved filesystem paths to an installed model's ONNX & token files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModelFiles {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: Option<PathBuf>,
    pub tokens: PathBuf,
}

const PARAKEET_SHA256: &[&str] = &[
    "1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9",
    "5793d0fd397c5778d2cf2126994d58e9d56b1be7c04d13c7a15bb1b4eafb16bf",
];

static CATALOG: &[LocalModelSpec] = &[
    LocalModelSpec {
        id: "whisper-base-int8",
        name: "Whisper Base",
        languages_label: "English, Hindi & Hinglish · Low RAM",
        license: "MIT",
        approx_size_mb: 165,
        recommended: true,
        kind: LocalModelKind::OfflineWhisper,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-base.tar.bz2",
        sha256_allowlist: &[],
        expected_files: &[
            "base-encoder.int8.onnx",
            "base-decoder.int8.onnx",
            "base-tokens.txt",
        ],
    },
    LocalModelSpec {
        id: "whisper-tiny-int8",
        name: "Whisper Tiny",
        languages_label: "English, Hindi & Hinglish · Ultra-Light",
        license: "MIT",
        approx_size_mb: 110,
        recommended: false,
        kind: LocalModelKind::OfflineWhisper,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-tiny.tar.bz2",
        sha256_allowlist: &[],
        expected_files: &[
            "tiny-encoder.int8.onnx",
            "tiny-decoder.int8.onnx",
            "tiny-tokens.txt",
        ],
    },
    LocalModelSpec {
        id: "whisper-small-int8",
        name: "Whisper Small",
        languages_label: "English, Hindi & Hinglish · Higher Accuracy",
        license: "MIT",
        approx_size_mb: 265,
        recommended: false,
        kind: LocalModelKind::OfflineWhisper,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-small.tar.bz2",
        sha256_allowlist: &[],
        expected_files: &[
            "small-encoder.int8.onnx",
            "small-decoder.int8.onnx",
            "small-tokens.txt",
        ],
    },
    LocalModelSpec {
        id: "parakeet-tdt-0.6b-v3-int8",
        name: "Parakeet TDT v3",
        languages_label: "English & European",
        license: "CC-BY-4.0",
        approx_size_mb: 465,
        recommended: false,
        kind: LocalModelKind::OfflineNemoTransducer,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2",
        sha256_allowlist: PARAKEET_SHA256,
        expected_files: &[
            "encoder.int8.onnx",
            "decoder.int8.onnx",
            "joiner.int8.onnx",
            "tokens.txt",
        ],
    },
    LocalModelSpec {
        id: "nemotron-3.5-0.6b-560ms-int8",
        name: "Nemotron 3.5 ASR",
        languages_label: "English, Hindi & Hinglish (Streaming)",
        license: "OpenMDW-1.1",
        approx_size_mb: 632,
        recommended: false,
        kind: LocalModelKind::OnlineTransducer,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11.tar.bz2",
        sha256_allowlist: &[],
        expected_files: &[
            "encoder.int8.onnx",
            "decoder.int8.onnx",
            "joiner.int8.onnx",
            "tokens.txt",
        ],
    },
];

/// Returns all supported offline models.
#[must_use]
pub fn model_catalog() -> &'static [LocalModelSpec] {
    CATALOG
}

/// Looks up a model specification by its stable identifier.
#[must_use]
pub fn find_model_spec(id: &str) -> Option<&'static LocalModelSpec> {
    let trimmed = id.trim();
    CATALOG.iter().find(|spec| spec.id == trimmed)
}

/// Pure testable resolver for the default offline models directory across platforms.
pub fn resolve_default_models_dir(
    is_windows: bool,
    is_macos: bool,
    local_appdata: Option<&std::ffi::OsStr>,
    appdata: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
    xdg_data_home: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, YapError> {
    fn non_empty(v: Option<&std::ffi::OsStr>) -> Option<&std::ffi::OsStr> {
        v.filter(|s| !s.is_empty())
    }

    if is_windows {
        let base = non_empty(local_appdata)
            .or_else(|| non_empty(appdata))
            .ok_or_else(|| {
                YapError::StorageError("LOCALAPPDATA environment variable is unset".into())
            })?;
        return Ok(PathBuf::from(base).join(APP_NAME).join("models"));
    }

    if is_macos {
        let home_dir = non_empty(home)
            .ok_or_else(|| YapError::StorageError("HOME environment variable is unset".into()))?;
        return Ok(PathBuf::from(home_dir)
            .join("Library")
            .join("Application Support")
            .join(APP_NAME)
            .join("models"));
    }

    if let Some(xdg) = non_empty(xdg_data_home) {
        return Ok(PathBuf::from(xdg).join(APP_NAME).join("models"));
    }
    let home_dir = non_empty(home)
        .ok_or_else(|| YapError::StorageError("HOME environment variable is unset".into()))?;
    Ok(PathBuf::from(home_dir)
        .join(".local")
        .join("share")
        .join(APP_NAME)
        .join("models"))
}

/// Default per-user directory for downloaded offline speech models:
/// `%LOCALAPPDATA%\Yap\models` (Windows), `~/Library/Application Support/Yap/models` (macOS),
/// or `$XDG_DATA_HOME/Yap/models` (other Unix).
pub fn default_models_dir() -> Result<PathBuf, YapError> {
    let local_appdata = std::env::var_os("LOCALAPPDATA");
    let appdata = std::env::var_os("APPDATA");
    let home = std::env::var_os("HOME");
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME");
    resolve_default_models_dir(
        cfg!(windows),
        cfg!(target_os = "macos"),
        local_appdata.as_deref(),
        appdata.as_deref(),
        home.as_deref(),
        xdg_data_home.as_deref(),
    )
}

/// Install directory for a specific model ID.
#[must_use]
pub fn model_install_dir(base_dir: &Path, model_id: &str) -> PathBuf {
    base_dir.join(model_id)
}

/// Returns `true` if every required ONNX/tokens file for `spec` exists under its install dir.
#[must_use]
pub fn is_model_installed(base_dir: &Path, spec: &LocalModelSpec) -> bool {
    let dir = model_install_dir(base_dir, spec.id);
    locate_model_files(&dir, spec).is_ok()
}

/// Locates the required ONNX and token files either at `dir` root or one subdirectory deep
/// (since `sherpa-onnx` `.tar.bz2` archives normally wrap files in a top-level folder).
pub fn locate_model_files(dir: &Path, spec: &LocalModelSpec) -> Result<LocalModelFiles, YapError> {
    if !dir.is_dir() {
        return Err(YapError::StorageError("Model directory not found".into()));
    }

    let search_root = if spec.expected_files.iter().all(|f| dir.join(f).is_file()) {
        dir.to_path_buf()
    } else {
        let mut found = None;
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && spec.expected_files.iter().all(|f| path.join(f).is_file()) {
                    found = Some(path);
                    break;
                }
            }
        }
        found.ok_or_else(|| YapError::StorageError("Model files are incomplete".into()))?
    };

    match spec.kind {
        LocalModelKind::OfflineWhisper => Ok(LocalModelFiles {
            encoder: search_root.join(spec.expected_files[0]),
            decoder: search_root.join(spec.expected_files[1]),
            joiner: None,
            tokens: search_root.join(spec.expected_files[2]),
        }),
        LocalModelKind::OfflineNemoTransducer | LocalModelKind::OnlineTransducer => {
            Ok(LocalModelFiles {
                encoder: search_root.join(spec.expected_files[0]),
                decoder: search_root.join(spec.expected_files[1]),
                joiner: Some(search_root.join(spec.expected_files[2])),
                tokens: search_root.join(spec.expected_files[3]),
            })
        }
    }
}

/// Computes total disk usage of a directory recursively (best-effort).
#[must_use]
pub fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        }
    }
    total
}

/// Builds status records for every catalog model.
#[must_use]
pub fn list_model_statuses(
    base_dir: &Path,
    active_model_id: Option<&str>,
) -> Vec<LocalModelStatus> {
    CATALOG
        .iter()
        .map(|spec| {
            let dir = model_install_dir(base_dir, spec.id);
            let installed = locate_model_files(&dir, spec).is_ok();
            let disk_bytes = if installed { dir_size_bytes(&dir) } else { 0 };
            let sha256_verified = installed && dir.join(".installed.json").is_file();
            LocalModelStatus {
                id: spec.id.to_owned(),
                name: spec.name.to_owned(),
                languages_label: spec.languages_label.to_owned(),
                license: spec.license.to_owned(),
                approx_size_mb: spec.approx_size_mb,
                recommended: spec.recommended,
                installed,
                disk_bytes,
                active: active_model_id == Some(spec.id),
                sha256_verified,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn resolves_platform_models_dir_correctly() {
        let mac = resolve_default_models_dir(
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
                .join(APP_NAME)
                .join("models")
        );

        let win = resolve_default_models_dir(
            true,
            false,
            Some(OsStr::new("C:\\Users\\Ada\\AppData\\Local")),
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            win,
            PathBuf::from("C:\\Users\\Ada\\AppData\\Local")
                .join(APP_NAME)
                .join("models")
        );

        let linux = resolve_default_models_dir(
            false,
            false,
            None,
            None,
            Some(OsStr::new("/home/ada")),
            None,
        )
        .unwrap();
        assert_eq!(
            linux,
            PathBuf::from("/home/ada")
                .join(".local")
                .join("share")
                .join(APP_NAME)
                .join("models")
        );
    }
}
