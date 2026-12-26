//! Local SQLite text-only dictation history store (`yap_core::traits::HistoryStore`).
//!
//! Zero audio bytes are ever stored in SQLite. History recording can be toggled on/off
//! cleanly at runtime via `set_enabled`.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use yap_core::config::{LanguageMode, VibePreset};
use yap_core::traits::{HistoryEntry, HistoryStore, NewHistoryEntry, YapError};

use crate::settings::app_data_dir;

const HISTORY_DB_FILENAME: &str = "history.db";

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS history_entries (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at_epoch_ms INTEGER NOT NULL,
    text                TEXT NOT NULL,
    raw_text            TEXT,
    target_app          TEXT,
    vibe                TEXT NOT NULL,
    language            TEXT NOT NULL,
    duration_ms         INTEGER NOT NULL,
    stt_latency_ms      INTEGER NOT NULL,
    cleanup_latency_ms  INTEGER
);

CREATE INDEX IF NOT EXISTS idx_history_created_at
    ON history_entries (created_at_epoch_ms DESC, id DESC);

CREATE VIRTUAL TABLE IF NOT EXISTS history_entries_fts USING fts5(
    text,
    raw_text,
    target_app,
    content='history_entries',
    content_rowid='id'
);

CREATE TRIGGER IF NOT EXISTS history_entries_ai AFTER INSERT ON history_entries BEGIN
    INSERT INTO history_entries_fts(rowid, text, raw_text, target_app)
    VALUES (new.id, new.text, COALESCE(new.raw_text, ''), COALESCE(new.target_app, ''));
END;

CREATE TRIGGER IF NOT EXISTS history_entries_ad AFTER DELETE ON history_entries BEGIN
    INSERT INTO history_entries_fts(history_entries_fts, rowid, text, raw_text, target_app)
    VALUES ('delete', old.id, old.text, COALESCE(old.raw_text, ''), COALESCE(old.target_app, ''));
END;

CREATE TRIGGER IF NOT EXISTS history_entries_au AFTER UPDATE ON history_entries BEGIN
    INSERT INTO history_entries_fts(history_entries_fts, rowid, text, raw_text, target_app)
    VALUES ('delete', old.id, old.text, COALESCE(old.raw_text, ''), COALESCE(old.target_app, ''));
    INSERT INTO history_entries_fts(rowid, text, raw_text, target_app)
    VALUES (new.id, new.text, COALESCE(new.raw_text, ''), COALESCE(new.target_app, ''));
END;
"#;

/// Local SQLite implementation of `yap_core::traits::HistoryStore`.
///
/// Stores strictly text transcripts and timing metadata (zero audio).
pub struct SqliteHistoryStore {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
    enabled: AtomicBool,
}

impl fmt::Debug for SqliteHistoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqliteHistoryStore")
            .field("in_memory", &self.path.is_none())
            .field("enabled", &self.is_enabled())
            .finish()
    }
}

impl SqliteHistoryStore {
    /// Opens (or creates) the history database at `%APPDATA%\Yap\history.db`.
    pub fn open_default() -> Result<Self, YapError> {
        let dir = app_data_dir()?;
        Self::open(dir.join(HISTORY_DB_FILENAME))
    }

    /// Opens (or creates) a SQLite history database at the specified path.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, YapError> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    YapError::StorageError(format!("Failed to create storage directory: {e}"))
                })?;
            }
        }
        let conn = Connection::open(&path_buf)
            .map_err(|e| YapError::StorageError(format!("Failed to open history database: {e}")))?;
        Self::initialize_connection(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: Some(path_buf),
            enabled: AtomicBool::new(true),
        })
    }

    /// Opens an ephemeral in-memory SQLite database (useful for tests or ephemeral sessions).
    pub fn open_in_memory() -> Result<Self, YapError> {
        let conn = Connection::open_in_memory().map_err(|e| {
            YapError::StorageError(format!("Failed to open in-memory history database: {e}"))
        })?;
        Self::initialize_connection(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: None,
            enabled: AtomicBool::new(true),
        })
    }

    fn initialize_connection(conn: &Connection) -> Result<(), YapError> {
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| YapError::StorageError(format!("Failed to set SQLite WAL mode: {e}")))?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| {
                YapError::StorageError(format!("Failed to set SQLite synchronous mode: {e}"))
            })?;
        conn.pragma_update(None, "cache_size", -512)
            .map_err(|e| YapError::StorageError(format!("Failed to set SQLite cache_size: {e}")))?;
        conn.pragma_update(None, "mmap_size", 0)
            .map_err(|e| YapError::StorageError(format!("Failed to set SQLite mmap_size: {e}")))?;
        conn.execute_batch(SCHEMA_SQL).map_err(|e| {
            YapError::StorageError(format!("Failed to initialize history schema: {e}"))
        })?;
        Ok(())
    }

    /// Asks SQLite to release unused page-cache and allocator memory back to the OS.
    pub fn shrink_memory(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch("PRAGMA shrink_memory;");
        }
    }

    /// Returns whether inserting new history entries is currently enabled.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    /// Toggles history recording on or off without deleting existing entries.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
    }

    /// Returns the database path on disk, or `None` if opened in memory.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Fetches a single entry by its database ID.
    pub fn get_by_id(&self, id: i64) -> Result<Option<HistoryEntry>, YapError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at_epoch_ms, text, raw_text, target_app, vibe, language, \
                        duration_ms, stt_latency_ms, cleanup_latency_ms \
                 FROM history_entries \
                 WHERE id = ?1",
            )
            .map_err(map_sqlite_err)?;
        stmt.query_row(params![id], row_to_history_entry)
            .optional()
            .map_err(map_sqlite_err)
    }

    /// Returns the total number of stored history entries.
    pub fn count(&self) -> Result<usize, YapError> {
        let conn = self.lock_conn()?;
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))
            .map_err(map_sqlite_err)?;
        Ok(usize::try_from(total).unwrap_or(0))
    }

    /// Exports all stored text-only history entries as pretty-printed JSON.
    pub fn export_json(&self) -> Result<String, YapError> {
        let entries = self.list_recent(usize::MAX)?;
        serde_json::to_string_pretty(&entries)
            .map_err(|e| YapError::StorageError(format!("Failed to serialize history export: {e}")))
    }

    /// Computes local dictation insights from up to 10,000 recent stored entries.
    pub fn compute_insights(
        &self,
        now_epoch_ms: i64,
    ) -> Result<yap_core::insights::DictationInsights, YapError> {
        let entries = self.list_recent(10_000)?;
        Ok(yap_core::insights::compute_insights(&entries, now_epoch_ms))
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, YapError> {
        self.conn
            .lock()
            .map_err(|_| YapError::StorageError("History database mutex was poisoned".into()))
    }
}

impl HistoryStore for SqliteHistoryStore {
    fn insert(&self, entry: &NewHistoryEntry) -> Result<i64, YapError> {
        if !self.is_enabled() {
            return Ok(0);
        }
        let conn = self.lock_conn()?;
        let vibe_str = vibe_to_str(entry.vibe);
        let lang_str = language_to_str(entry.language);
        let duration_ms = i64::from(entry.duration_ms);
        let stt_latency_ms = i64::try_from(entry.stt_latency_ms).unwrap_or(i64::MAX);
        let cleanup_latency_ms = entry
            .cleanup_latency_ms
            .map(|ms| i64::try_from(ms).unwrap_or(i64::MAX));

        conn.execute(
            "INSERT INTO history_entries \
             (created_at_epoch_ms, text, raw_text, target_app, vibe, language, \
              duration_ms, stt_latency_ms, cleanup_latency_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                entry.created_at_epoch_ms,
                &entry.text,
                &entry.raw_text,
                &entry.target_app,
                vibe_str,
                lang_str,
                duration_ms,
                stt_latency_ms,
                cleanup_latency_ms,
            ],
        )
        .map_err(map_sqlite_err)?;

        Ok(conn.last_insert_rowid())
    }

    fn list_recent(&self, limit: usize) -> Result<Vec<HistoryEntry>, YapError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        let sql_limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at_epoch_ms, text, raw_text, target_app, vibe, language, \
                        duration_ms, stt_latency_ms, cleanup_latency_ms \
                 FROM history_entries \
                 ORDER BY created_at_epoch_ms DESC, id DESC \
                 LIMIT ?1",
            )
            .map_err(map_sqlite_err)?;
        let rows = stmt
            .query_map(params![sql_limit], row_to_history_entry)
            .map_err(map_sqlite_err)?;
        collect_entries(rows)
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>, YapError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.list_recent(limit);
        }

        let conn = self.lock_conn()?;
        let sql_limit = i64::try_from(limit).unwrap_or(i64::MAX);

        // First try fast FTS5 prefix search for clean word queries.
        if let Some(fts_query) = build_fts5_query(trimmed) {
            let mut stmt = conn
                .prepare(
                    "SELECT h.id, h.created_at_epoch_ms, h.text, h.raw_text, h.target_app, \
                            h.vibe, h.language, h.duration_ms, h.stt_latency_ms, \
                            h.cleanup_latency_ms \
                     FROM history_entries h \
                     JOIN history_entries_fts f ON f.rowid = h.id \
                     WHERE history_entries_fts MATCH ?1 \
                     ORDER BY h.created_at_epoch_ms DESC, h.id DESC \
                     LIMIT ?2",
                )
                .map_err(map_sqlite_err)?;
            let fts_entries =
                match stmt.query_map(params![fts_query, sql_limit], row_to_history_entry) {
                    Ok(rows) => collect_entries(rows)?,
                    Err(_) => Vec::new(),
                };
            if !fts_entries.is_empty() {
                return Ok(fts_entries);
            }
        }

        // Fall back to escaped case-insensitive LIKE for substrings / symbols (e.g. "C++", ".exe").
        let pattern = format!("%{}%", escape_like_pattern(trimmed));
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at_epoch_ms, text, raw_text, target_app, vibe, language, \
                        duration_ms, stt_latency_ms, cleanup_latency_ms \
                 FROM history_entries \
                 WHERE text LIKE ?1 ESCAPE '\\' \
                    OR COALESCE(raw_text, '') LIKE ?1 ESCAPE '\\' \
                    OR COALESCE(target_app, '') LIKE ?1 ESCAPE '\\' \
                 ORDER BY created_at_epoch_ms DESC, id DESC \
                 LIMIT ?2",
            )
            .map_err(map_sqlite_err)?;
        let rows = stmt
            .query_map(params![pattern, sql_limit], row_to_history_entry)
            .map_err(map_sqlite_err)?;
        collect_entries(rows)
    }

    fn delete(&self, id: i64) -> Result<bool, YapError> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM history_entries WHERE id = ?1", params![id])
            .map_err(map_sqlite_err)?;
        Ok(affected > 0)
    }

    fn clear(&self) -> Result<usize, YapError> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM history_entries", [])
            .map_err(map_sqlite_err)?;
        Ok(affected)
    }

    fn purge_older_than(&self, cutoff_epoch_ms: i64) -> Result<usize, YapError> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "DELETE FROM history_entries WHERE created_at_epoch_ms < ?1",
                params![cutoff_epoch_ms],
            )
            .map_err(map_sqlite_err)?;
        Ok(affected)
    }
}

fn collect_entries<I>(rows: I) -> Result<Vec<HistoryEntry>, YapError>
where
    I: Iterator<Item = rusqlite::Result<HistoryEntry>>,
{
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row.map_err(map_sqlite_err)?);
    }
    Ok(entries)
}

fn row_to_history_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    let vibe_str: String = row.get(5)?;
    let lang_str: String = row.get(6)?;
    let duration_raw: i64 = row.get(7)?;
    let stt_latency_raw: i64 = row.get(8)?;
    let cleanup_latency_raw: Option<i64> = row.get(9)?;

    Ok(HistoryEntry {
        id: row.get(0)?,
        created_at_epoch_ms: row.get(1)?,
        text: row.get(2)?,
        raw_text: row.get(3)?,
        target_app: row.get(4)?,
        vibe: str_to_vibe(&vibe_str),
        language: str_to_language(&lang_str),
        duration_ms: u32::try_from(duration_raw.max(0)).unwrap_or(u32::MAX),
        stt_latency_ms: u64::try_from(stt_latency_raw.max(0)).unwrap_or(0),
        cleanup_latency_ms: cleanup_latency_raw.map(|v| u64::try_from(v.max(0)).unwrap_or(0)),
    })
}

fn build_fts5_query(query: &str) -> Option<String> {
    let mut terms = Vec::new();
    for raw_token in query.split_whitespace() {
        // If the token contains punctuation/symbols (e.g. "C++", "foo.exe"), skip FTS5
        // so the exact escaped LIKE fallback matches the symbols accurately.
        if raw_token.is_empty() || !raw_token.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return None;
        }
        terms.push(format!("\"{raw_token}\"*"));
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" AND "))
    }
}

fn escape_like_pattern(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            other => escaped.push(other),
        }
    }
    escaped
}

const fn vibe_to_str(vibe: VibePreset) -> &'static str {
    match vibe {
        VibePreset::Raw => "raw",
        VibePreset::Clean => "clean",
        VibePreset::Casual => "casual",
        VibePreset::Formal => "formal",
    }
}

fn str_to_vibe(raw: &str) -> VibePreset {
    match raw {
        "raw" => VibePreset::Raw,
        "casual" => VibePreset::Casual,
        "formal" => VibePreset::Formal,
        _ => VibePreset::Clean,
    }
}

const fn language_to_str(language: LanguageMode) -> &'static str {
    match language {
        LanguageMode::Auto => "auto",
        LanguageMode::English => "english",
        LanguageMode::HindiDevanagari => "hindi_devanagari",
        LanguageMode::HinglishRoman => "hinglish_roman",
        LanguageMode::HinglishToEnglish => "hinglish_to_english",
    }
}

fn str_to_language(raw: &str) -> LanguageMode {
    match raw {
        "english" => LanguageMode::English,
        "hindi_devanagari" => LanguageMode::HindiDevanagari,
        "hinglish_roman" => LanguageMode::HinglishRoman,
        "hinglish_to_english" => LanguageMode::HinglishToEnglish,
        _ => LanguageMode::Auto,
    }
}

fn map_sqlite_err(err: rusqlite::Error) -> YapError {
    // Only surface SQLite error category/code, never arbitrary bound transcript data.
    match err {
        rusqlite::Error::SqliteFailure(sqlite_err, _) => {
            YapError::StorageError(format!("SQLite error ({:?})", sqlite_err.code))
        }
        other => YapError::StorageError(format!("SQLite operation failed: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDbPath(PathBuf);

    impl TempDbPath {
        fn new(label: &str) -> Self {
            let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "yap_storage_test_{}_{}_{}",
                std::process::id(),
                label,
                n
            ));
            Self(dir)
        }

        fn db_path(&self) -> PathBuf {
            self.0.join("history.db")
        }
    }

    impl Drop for TempDbPath {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_entry(ts: i64, text: &str, app: Option<&str>) -> NewHistoryEntry {
        NewHistoryEntry {
            created_at_epoch_ms: ts,
            text: text.to_owned(),
            raw_text: Some(format!("raw {text}")),
            target_app: app.map(ToOwned::to_owned),
            vibe: VibePreset::Clean,
            language: LanguageMode::HinglishToEnglish,
            duration_ms: 2_400,
            stt_latency_ms: 310,
            cleanup_latency_ms: Some(180),
        }
    }

    #[test]
    fn crud_recent_delete_clear_and_purge() {
        let store = SqliteHistoryStore::open_in_memory().expect("open in-memory db");
        assert_eq!(store.count().unwrap(), 0);

        let id1 = store
            .insert(&sample_entry(1_000, "First sentence.", Some("notepad.exe")))
            .unwrap();
        let id2 = store
            .insert(&sample_entry(2_000, "Second sentence.", Some("chrome.exe")))
            .unwrap();
        let id3 = store
            .insert(&sample_entry(3_000, "Third sentence.", Some("Code.exe")))
            .unwrap();

        assert_eq!(store.count().unwrap(), 3);

        // Most recent first
        let recent = store.list_recent(2).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].id, id3);
        assert_eq!(recent[0].text, "Third sentence.");
        assert_eq!(recent[0].language, LanguageMode::HinglishToEnglish);
        assert_eq!(recent[1].id, id2);

        // Delete single item
        assert!(store.delete(id2).unwrap());
        assert!(!store.delete(id2).unwrap());
        assert_eq!(store.count().unwrap(), 2);
        assert!(store.get_by_id(id2).unwrap().is_none());

        // Purge older than 2500ms removes id1 (1000ms), keeps id3 (3000ms)
        let purged = store.purge_older_than(2_500).unwrap();
        assert_eq!(purged, 1);
        assert!(store.get_by_id(id1).unwrap().is_none());
        assert!(store.get_by_id(id3).unwrap().is_some());

        // Clear all
        let cleared = store.clear().unwrap();
        assert_eq!(cleared, 1);
        assert_eq!(store.count().unwrap(), 0);
    }

    #[test]
    fn search_supports_fts_and_symbol_substrings() {
        let store = SqliteHistoryStore::open_in_memory().unwrap();
        store
            .insert(&sample_entry(
                1_000,
                "Let's meet tomorrow at 4 PM for the C++ project.",
                Some("WhatsApp.exe"),
            ))
            .unwrap();
        store
            .insert(&sample_entry(
                2_000,
                "Please review the Rust pull request.",
                Some("chrome.exe"),
            ))
            .unwrap();
        store
            .insert(&sample_entry(
                3_000,
                "Kal shaam ko chai peete hain.",
                Some("Discord.exe"),
            ))
            .unwrap();

        // FTS5 keyword & prefix match
        let rust_hits = store.search("Rust", 10).unwrap();
        assert_eq!(rust_hits.len(), 1);
        assert!(rust_hits[0].text.contains("Rust"));

        // Multi-word FTS5 match
        let chai_hits = store.search("kal chai", 10).unwrap();
        assert_eq!(chai_hits.len(), 1);
        assert_eq!(chai_hits[0].target_app.as_deref(), Some("Discord.exe"));

        // Symbol / substring fallback ("C++")
        let cpp_hits = store.search("C++", 10).unwrap();
        assert_eq!(cpp_hits.len(), 1);
        assert!(cpp_hits[0].text.contains("C++"));

        // Target app match
        let app_hits = store.search("WhatsApp", 10).unwrap();
        assert_eq!(app_hits.len(), 1);

        // Blank query falls back to recent
        let all = store.search("   ", 10).unwrap();
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn toggle_off_prevents_inserts_without_wiping_existing() {
        let store = SqliteHistoryStore::open_in_memory().unwrap();
        let first_id = store
            .insert(&sample_entry(1_000, "Saved while enabled", None))
            .unwrap();
        assert!(first_id > 0);

        store.set_enabled(false);
        assert!(!store.is_enabled());
        let skipped = store
            .insert(&sample_entry(2_000, "Not saved while disabled", None))
            .unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(store.count().unwrap(), 1);

        store.set_enabled(true);
        let next_id = store
            .insert(&sample_entry(3_000, "Saved after re-enabling", None))
            .unwrap();
        assert!(next_id > first_id);
        assert_eq!(store.count().unwrap(), 2);
    }

    #[test]
    fn schema_contains_zero_audio_or_blob_columns() {
        let temp = TempDbPath::new("schema");
        let store = SqliteHistoryStore::open(temp.db_path()).unwrap();
        let conn = store.lock_conn().unwrap();
        let mut stmt = conn.prepare("PRAGMA table_info(history_entries)").unwrap();
        let columns: Vec<(String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();

        assert!(!columns.is_empty());
        for (name, col_type) in &columns {
            let name_lower = name.to_ascii_lowercase();
            let type_lower = col_type.to_ascii_lowercase();
            assert!(
                !name_lower.contains("audio"),
                "unexpected audio column: {name}"
            );
            assert!(!name_lower.contains("wav"), "unexpected wav column: {name}");
            assert!(!name_lower.contains("pcm"), "unexpected pcm column: {name}");
            assert!(
                !name_lower.contains("secret"),
                "unexpected secret column: {name}"
            );
            assert!(
                !name_lower.contains("api_key"),
                "unexpected key column: {name}"
            );
            assert_ne!(type_lower, "blob", "unexpected BLOB column: {name}");
        }
    }

    #[test]
    fn debug_redacts_history_contents() {
        let store = SqliteHistoryStore::open_in_memory().unwrap();
        store
            .insert(&sample_entry(1_000, "TOP_SECRET_TRANSCRIPT_TEXT", None))
            .unwrap();
        let debug_str = format!("{store:?}");
        assert!(!debug_str.contains("TOP_SECRET_TRANSCRIPT_TEXT"));
    }

    #[test]
    fn compute_insights_aggregates_stored_history_rows() {
        let store = SqliteHistoryStore::open_in_memory().unwrap();
        let day_ms = 86_400_000_i64;
        let today = yap_core::insights::days_from_civil(2026, 12, 25);
        let now_ms = today * day_ms + 3_600_000;

        store
            .insert(&sample_entry(
                (today - 1) * day_ms + 1_000,
                "Ship clean Rust insights module.",
                Some("Code.exe"),
            ))
            .unwrap();
        store
            .insert(&sample_entry(
                today * day_ms + 2_000,
                "Check Chrome tabs for design review.",
                Some("chrome.exe"),
            ))
            .unwrap();

        let insights = store.compute_insights(now_ms).unwrap();
        assert_eq!(insights.total_dictations, 2);
        assert_eq!(insights.total_words, 11);
        assert_eq!(insights.current_streak_days, 2);
        assert_eq!(insights.longest_streak_days, 2);
        assert_eq!(insights.unique_app_count, 2);
        assert_eq!(insights.heatmap.len(), 140);
        assert_eq!(insights.heatmap.last().unwrap().date_ymd, "2026-12-25");
        assert_eq!(insights.apps_breakdown.len(), 6);
        assert_eq!(insights.apps_breakdown[0].category_id, "code");
        assert_eq!(insights.apps_breakdown[0].count, 1);
        assert_eq!(insights.apps_breakdown[1].category_id, "browser");
        assert_eq!(insights.apps_breakdown[1].count, 1);
    }

    #[test]
    fn shrink_memory_succeeds_and_queries_keep_working() {
        let store = SqliteHistoryStore::open_in_memory().unwrap();
        store
            .insert(&sample_entry(
                1_000,
                "Hello shrink test.",
                Some("notepad.exe"),
            ))
            .unwrap();
        store.shrink_memory();
        assert_eq!(store.count().unwrap(), 1);
    }
}
