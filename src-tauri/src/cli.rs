//! Minimal zero-dependency CLI flag parser for Yap daemon and dev commands.

use yap_core::config::VibePreset;
use yap_core::identity::{APP_NAME, DEFAULT_STT_MODEL, MAX_ACCURACY_STT_MODEL};

/// Supported startup modes for the `yap.exe` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliMode {
    /// Normal tray-only dictation daemon (zero WebView at startup unless explicitly requested
    /// or first-run onboarding is needed).
    Daemon {
        bench_idle: bool,
        open_settings: bool,
        open_onboarding: bool,
    },
    /// Read API key cleanly from stdin into Windows Credential Manager (never echoed/logged).
    SetApiKey,
    /// Validate the stored API key via `GET {base_url}/models`.
    CheckKey,
    /// Set the hold talk hotkey manually (e.g. `right-alt`, `f5`, `ctrl+space`).
    SetHotkey { spec: String },
    /// Print the currently configured hold talk hotkey.
    ShowHotkey,
    /// Interactively capture a key or combo from the keyboard and save it as the talk hotkey.
    RecordHotkey,
    /// Showcase the native animated Dynamic Notch overlay (~4.6 s demo) and exit cleanly.
    PreviewNotch,
    /// Set the cloud STT model (`turbo`, `v3`, or a custom model ID).
    SetSttModel { model_id: String },
    /// Add or update a custom personal dictionary word (with optional phonetic hint).
    AddWord {
        term: String,
        phonetic_hint: Option<String>,
    },
    /// List configured personal dictionary words.
    ListWords,
    /// Remove a custom personal dictionary word.
    RemoveWord { term: String },
    /// Set a per-app vibe override for an executable name (e.g. `windowsterminal.exe`).
    SetAppVibe { exe: String, vibe: VibePreset },
    /// Clear a per-app vibe override for an executable name.
    ClearAppVibe { exe: String },
    /// Add or update a voice snippet in `%APPDATA%\Yap\config.json`.
    AddSnippet {
        trigger: String,
        replacement: String,
        inline: bool,
    },
    /// List configured voice snippet triggers (privacy-safe: triggers & mode only, no payloads).
    ListSnippets,
    /// Remove a voice snippet matching the given trigger.
    RemoveSnippet { trigger: String },
    /// Evaluate Word Error Rate from a JSON manifest of `{ clip, reference, yap, baseline }`.
    ScoreWer { manifest_path: String },
    /// Print structured JSON health diagnostics (zero secrets/PII) and exit.
    Health,
    /// Print CLI help and exit 0.
    Help,
}

/// Resolves shorthand STT model aliases (`turbo`, `v3`) or accepts a custom model ID.
pub fn resolve_stt_model_spec(spec: &str) -> Result<String, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("STT model cannot be empty (use `turbo`, `v3`, or a custom model ID).".into());
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "turbo" => Ok(DEFAULT_STT_MODEL.to_owned()),
        "v3" => Ok(MAX_ACCURACY_STT_MODEL.to_owned()),
        _ => Ok(trimmed.to_owned()),
    }
}

/// Parses a `VibePreset` from CLI text (`raw`, `clean`, `casual`, `formal`).
pub fn parse_vibe_preset(raw: &str) -> Result<VibePreset, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "raw" => Ok(VibePreset::Raw),
        "clean" => Ok(VibePreset::Clean),
        "casual" => Ok(VibePreset::Casual),
        "formal" => Ok(VibePreset::Formal),
        other => Err(format!(
            "Unknown vibe '{other}'. Expected one of: raw, clean, casual, formal."
        )),
    }
}

/// Parses command-line arguments (excluding `argv[0]`).
pub fn parse_args<I, S>(args: I) -> Result<CliMode, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    if items.is_empty() {
        return Ok(CliMode::Daemon {
            bench_idle: false,
            open_settings: false,
            open_onboarding: false,
        });
    }

    match items[0].as_str() {
        "--set-api-key" => {
            if items.len() != 1 {
                return Err(format!(
                    "Conflicting arguments: '{}' cannot be combined with '--set-api-key'.",
                    items[1]
                ));
            }
            Ok(CliMode::SetApiKey)
        }
        "--check-key" => {
            if items.len() != 1 {
                return Err(format!(
                    "Conflicting arguments: '{}' cannot be combined with '--check-key'.",
                    items[1]
                ));
            }
            Ok(CliMode::CheckKey)
        }
        "--set-hotkey" => {
            if items.len() != 2 {
                return Err(
                    "Usage: yap.exe --set-hotkey <spec>  (e.g. right-alt, right-shift, f5, ctrl+space)"
                        .into(),
                );
            }
            Ok(CliMode::SetHotkey {
                spec: items[1].clone(),
            })
        }
        "--show-hotkey" => {
            if items.len() != 1 {
                return Err(format!(
                    "Unexpected argument '{}' for '--show-hotkey'.",
                    items[1]
                ));
            }
            Ok(CliMode::ShowHotkey)
        }
        "--record-hotkey" => {
            if items.len() != 1 {
                return Err(format!(
                    "Unexpected argument '{}' for '--record-hotkey'.",
                    items[1]
                ));
            }
            Ok(CliMode::RecordHotkey)
        }
        "--preview-notch" => {
            if items.len() != 1 {
                return Err(format!(
                    "Unexpected argument '{}' for '--preview-notch'.",
                    items[1]
                ));
            }
            Ok(CliMode::PreviewNotch)
        }
        "--set-stt-model" => {
            if items.len() != 2 {
                return Err("Usage: yap.exe --set-stt-model <turbo|v3|<custom-model-id>>".into());
            }
            Ok(CliMode::SetSttModel {
                model_id: resolve_stt_model_spec(&items[1])?,
            })
        }
        "--add-word" => {
            if items.len() == 2 {
                Ok(CliMode::AddWord {
                    term: items[1].clone(),
                    phonetic_hint: None,
                })
            } else if items.len() == 4 && items[2] == "--hint" {
                Ok(CliMode::AddWord {
                    term: items[1].clone(),
                    phonetic_hint: Some(items[3].clone()),
                })
            } else {
                Err("Usage: yap.exe --add-word <term> [--hint <phonetic>]".into())
            }
        }
        "--list-words" => {
            if items.len() != 1 {
                return Err(format!(
                    "Unexpected argument '{}' for '--list-words'.",
                    items[1]
                ));
            }
            Ok(CliMode::ListWords)
        }
        "--remove-word" => {
            if items.len() != 2 {
                return Err("Usage: yap.exe --remove-word <term>".into());
            }
            Ok(CliMode::RemoveWord {
                term: items[1].clone(),
            })
        }
        "--set-app-vibe" => {
            if items.len() != 3 {
                return Err("Usage: yap.exe --set-app-vibe <exe> <raw|clean|casual|formal>".into());
            }
            Ok(CliMode::SetAppVibe {
                exe: items[1].clone(),
                vibe: parse_vibe_preset(&items[2])?,
            })
        }
        "--clear-app-vibe" => {
            if items.len() != 2 {
                return Err("Usage: yap.exe --clear-app-vibe <exe>".into());
            }
            Ok(CliMode::ClearAppVibe {
                exe: items[1].clone(),
            })
        }
        "--bench-idle" => {
            if items.len() != 1 {
                return Err(format!(
                    "Conflicting arguments: '{}' cannot be combined with '--bench-idle'.",
                    items[1]
                ));
            }
            Ok(CliMode::Daemon {
                bench_idle: true,
                open_settings: false,
                open_onboarding: false,
            })
        }
        "--open-settings" => {
            if items.len() != 1 {
                return Err(format!(
                    "Conflicting arguments: '{}' cannot be combined with '--open-settings'.",
                    items[1]
                ));
            }
            Ok(CliMode::Daemon {
                bench_idle: false,
                open_settings: true,
                open_onboarding: false,
            })
        }
        "--open-onboarding" => {
            if items.len() != 1 {
                return Err(format!(
                    "Conflicting arguments: '{}' cannot be combined with '--open-onboarding'.",
                    items[1]
                ));
            }
            Ok(CliMode::Daemon {
                bench_idle: false,
                open_settings: false,
                open_onboarding: true,
            })
        }
        "--list-snippets" => {
            if items.len() != 1 {
                return Err(format!(
                    "Unexpected argument '{}' for '--list-snippets'.",
                    items[1]
                ));
            }
            Ok(CliMode::ListSnippets)
        }
        "--add-snippet" => {
            let mut inline = false;
            let mut positional = Vec::new();
            for arg in &items[1..] {
                if arg == "--inline" {
                    inline = true;
                } else {
                    positional.push(arg.clone());
                }
            }
            if positional.len() != 2 {
                return Err(
                    "Usage: yap.exe --add-snippet <trigger> <replacement> [--inline]".into(),
                );
            }
            Ok(CliMode::AddSnippet {
                trigger: positional.remove(0),
                replacement: positional.remove(0),
                inline,
            })
        }
        "--remove-snippet" => {
            if items.len() != 2 {
                return Err("Usage: yap.exe --remove-snippet <trigger>".into());
            }
            Ok(CliMode::RemoveSnippet {
                trigger: items[1].clone(),
            })
        }
        "--score-wer" => {
            if items.len() != 2 {
                return Err("Usage: yap.exe --score-wer <manifest.json>".into());
            }
            Ok(CliMode::ScoreWer {
                manifest_path: items[1].clone(),
            })
        }
        "--health" => {
            if items.len() != 1 {
                return Err(format!(
                    "Unexpected argument '{}' for '--health'.",
                    items[1]
                ));
            }
            Ok(CliMode::Health)
        }
        "--help" | "-h" => Ok(CliMode::Help),
        other => Err(format!(
            "Unknown argument '{other}'. Run with --help for usage."
        )),
    }
}

/// Returns concise CLI usage text referencing the single `APP_NAME` identity constant.
#[must_use]
pub fn usage_text() -> String {
    format!(
        "{APP_NAME} — Privacy-first voice dictation daemon (Windows & macOS)\n\n\
         Usage:\n  \
           yap                                            Start tray/menu-bar dictation daemon (zero WebView at startup)\n  \
           yap --open-settings                            Start daemon and open the Settings window\n  \
           yap --open-onboarding                          Start daemon and open the 3-screen Onboarding wizard\n  \
           yap --set-api-key                              Read API key from stdin into OS keychain / Credential Manager\n  \
           yap --check-key                                Validate stored API key via GET /models\n  \
           yap --set-hotkey <spec>                        Set talk hotkey (e.g. right-alt, right-option, f5, ctrl+space)\n  \
           yap --show-hotkey                              Show currently configured talk hotkey\n  \
           yap --record-hotkey                            Interactively press a key or combo to set your talk hotkey\n  \
           yap --preview-notch                            Run a 4.6-second live preview of the Apple Dynamic Island overlay\n  \
           yap --set-stt-model <turbo|v3|model-id>        Switch cloud Whisper model (turbo = fast, v3 = max accuracy)\n  \
           yap --add-word <term> [--hint <phonetic>]      Add or update a personal dictionary word\n  \
           yap --list-words                               List configured personal dictionary words\n  \
           yap --remove-word <term>                       Remove a personal dictionary word\n  \
           yap --set-app-vibe <exe> <vibe>                Set per-app vibe (raw, clean, casual, formal)\n  \
           yap --clear-app-vibe <exe>                     Clear a per-app vibe override\n  \
           yap --add-snippet <trigger> <replacement>      Add or update a voice snippet (add --inline for inline phrase mode)\n  \
           yap --list-snippets                            List configured snippet triggers (payloads hidden)\n  \
           yap --remove-snippet <trigger>                 Remove a voice snippet by trigger\n  \
           yap --score-wer <manifest.json>                Compute EN/HI/Hinglish WER from a clip manifest JSON\n  \
           yap --health                                   Print structured health diagnostics JSON (zero secrets)\n  \
           yap --bench-idle                               Start daemon in idle benchmark mode\n  \
           yap --help                                     Show this help message\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_mode_is_daemon() {
        assert_eq!(
            parse_args(std::iter::empty::<&str>()).unwrap(),
            CliMode::Daemon {
                bench_idle: false,
                open_settings: false,
                open_onboarding: false,
            }
        );
    }

    #[test]
    fn parses_all_supported_flags() {
        assert_eq!(parse_args(["--set-api-key"]).unwrap(), CliMode::SetApiKey);
        assert_eq!(parse_args(["--check-key"]).unwrap(), CliMode::CheckKey);
        assert_eq!(
            parse_args(["--set-hotkey", "right-alt"]).unwrap(),
            CliMode::SetHotkey {
                spec: "right-alt".into()
            }
        );
        assert_eq!(parse_args(["--show-hotkey"]).unwrap(), CliMode::ShowHotkey);
        assert_eq!(
            parse_args(["--record-hotkey"]).unwrap(),
            CliMode::RecordHotkey
        );
        assert_eq!(
            parse_args(["--preview-notch"]).unwrap(),
            CliMode::PreviewNotch
        );
        assert_eq!(
            parse_args(["--bench-idle"]).unwrap(),
            CliMode::Daemon {
                bench_idle: true,
                open_settings: false,
                open_onboarding: false,
            }
        );
        assert_eq!(
            parse_args(["--open-settings"]).unwrap(),
            CliMode::Daemon {
                bench_idle: false,
                open_settings: true,
                open_onboarding: false,
            }
        );
        assert_eq!(
            parse_args(["--open-onboarding"]).unwrap(),
            CliMode::Daemon {
                bench_idle: false,
                open_settings: false,
                open_onboarding: true,
            }
        );
        assert_eq!(parse_args(["--health"]).unwrap(), CliMode::Health);
        assert_eq!(parse_args(["--help"]).unwrap(), CliMode::Help);
        assert_eq!(parse_args(["-h"]).unwrap(), CliMode::Help);
    }

    #[test]
    fn parses_phase3_model_dictionary_and_app_vibe_commands() {
        assert_eq!(
            parse_args(["--set-stt-model", "turbo"]).unwrap(),
            CliMode::SetSttModel {
                model_id: DEFAULT_STT_MODEL.into()
            }
        );
        assert_eq!(
            parse_args(["--set-stt-model", "v3"]).unwrap(),
            CliMode::SetSttModel {
                model_id: MAX_ACCURACY_STT_MODEL.into()
            }
        );
        assert_eq!(
            parse_args(["--set-stt-model", "whisper-1"]).unwrap(),
            CliMode::SetSttModel {
                model_id: "whisper-1".into()
            }
        );
        assert_eq!(
            parse_args(["--add-word", "HushFlow"]).unwrap(),
            CliMode::AddWord {
                term: "HushFlow".into(),
                phonetic_hint: None,
            }
        );
        assert_eq!(
            parse_args(["--add-word", "Kaser", "--hint", "Kaiser"]).unwrap(),
            CliMode::AddWord {
                term: "Kaser".into(),
                phonetic_hint: Some("Kaiser".into()),
            }
        );
        assert_eq!(parse_args(["--list-words"]).unwrap(), CliMode::ListWords);
        assert_eq!(
            parse_args(["--remove-word", "Kaser"]).unwrap(),
            CliMode::RemoveWord {
                term: "Kaser".into()
            }
        );
        assert_eq!(
            parse_args(["--set-app-vibe", "WindowsTerminal.exe", "raw"]).unwrap(),
            CliMode::SetAppVibe {
                exe: "WindowsTerminal.exe".into(),
                vibe: VibePreset::Raw,
            }
        );
        assert_eq!(
            parse_args(["--clear-app-vibe", "WindowsTerminal.exe"]).unwrap(),
            CliMode::ClearAppVibe {
                exe: "WindowsTerminal.exe".into(),
            }
        );
    }

    #[test]
    fn parses_voice_snippet_commands() {
        assert_eq!(
            parse_args(["--add-snippet", "my email", "student@example.edu"]).unwrap(),
            CliMode::AddSnippet {
                trigger: "my email".into(),
                replacement: "student@example.edu".into(),
                inline: false,
            }
        );
        assert_eq!(
            parse_args(["--add-snippet", "omw", "on my way", "--inline"]).unwrap(),
            CliMode::AddSnippet {
                trigger: "omw".into(),
                replacement: "on my way".into(),
                inline: true,
            }
        );
        assert_eq!(
            parse_args(["--list-snippets"]).unwrap(),
            CliMode::ListSnippets
        );
        assert_eq!(
            parse_args(["--remove-snippet", "my email"]).unwrap(),
            CliMode::RemoveSnippet {
                trigger: "my email".into(),
            }
        );
    }

    #[test]
    fn rejects_unknown_or_conflicting_flags() {
        assert!(parse_args(["--bogus"]).is_err());
        assert!(parse_args(["--set-api-key", "--check-key"]).is_err());
        assert!(parse_args(["--open-settings", "--bench-idle"]).is_err());
        assert!(parse_args(["--open-onboarding", "extra"]).is_err());
        assert!(parse_args(["--set-hotkey"]).is_err());
        assert!(parse_args(["--show-hotkey", "extra"]).is_err());
        assert!(parse_args(["--record-hotkey", "extra"]).is_err());
        assert!(parse_args(["--preview-notch", "extra"]).is_err());
        assert!(parse_args(["--set-stt-model"]).is_err());
        assert!(parse_args(["--set-stt-model", "   "]).is_err());
        assert!(parse_args(["--add-word"]).is_err());
        assert!(parse_args(["--add-word", "Foo", "--bad", "Bar"]).is_err());
        assert!(parse_args(["--list-words", "extra"]).is_err());
        assert!(parse_args(["--remove-word"]).is_err());
        assert!(parse_args(["--set-app-vibe", "Code.exe"]).is_err());
        assert!(parse_args(["--set-app-vibe", "Code.exe", "invalid"]).is_err());
        assert!(parse_args(["--clear-app-vibe"]).is_err());
        assert!(parse_args(["--add-snippet", "only-one-arg"]).is_err());
        assert!(parse_args(["--remove-snippet"]).is_err());
        assert!(parse_args(["--list-snippets", "extra"]).is_err());
    }

    #[test]
    fn usage_mentions_app_name_and_commands() {
        let usage = usage_text();
        assert!(usage.contains(APP_NAME));
        assert!(usage.contains("--open-settings"));
        assert!(usage.contains("--open-onboarding"));
        assert!(usage.contains("--set-hotkey"));
        assert!(usage.contains("--show-hotkey"));
        assert!(usage.contains("--record-hotkey"));
        assert!(usage.contains("--preview-notch"));
        assert!(usage.contains("--set-stt-model"));
        assert!(usage.contains("--add-word"));
        assert!(usage.contains("--list-words"));
        assert!(usage.contains("--remove-word"));
        assert!(usage.contains("--set-app-vibe"));
        assert!(usage.contains("--clear-app-vibe"));
        assert!(usage.contains("--add-snippet"));
        assert!(usage.contains("--list-snippets"));
        assert!(usage.contains("--remove-snippet"));
    }
}
