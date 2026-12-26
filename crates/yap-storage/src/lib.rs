//! Local SQLite text-only history and JSON settings persistence for Yap.
//!
//! Privacy invariants:
//! - Zero audio is ever stored on disk (only text transcripts & non-sensitive metadata).
//! - API keys and secrets are NEVER stored in `config.json` or SQLite (Windows Credential
//!   Manager only).
//! - No raw transcript contents are ever emitted to logs or `Debug` output.

pub mod history;
pub mod settings;

pub use history::SqliteHistoryStore;
pub use settings::{app_data_dir, SettingsStore};
