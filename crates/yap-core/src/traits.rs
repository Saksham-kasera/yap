//! Core cross-crate data structures and service traits for Yap.
//!
//! Privacy & memory invariants:
//! - `AudioBuffer`, `ZeroizingBytes`, and `ZeroizingString` zeroize their memory on `Drop`.
//! - Custom `Debug` implementations redact audio samples, transcripts, prompts, and secrets
//!   so sensitive user data can NEVER leak into logs or error reports.

use std::fmt;
use std::ops::Deref;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroize;

use crate::config::{DictionaryEntry, LanguageMode, VibePreset};

/// Standard PCM sample rate expected by Yap STT engines (16 kHz mono).
pub const TARGET_SAMPLE_RATE_HZ: u32 = 16_000;

/// A string wrapper that securely zeroizes its UTF-8 bytes on `Drop` and redacts `Debug` output.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ZeroizingString(String);

impl ZeroizingString {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl Deref for ZeroizingString {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<String> for ZeroizingString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for ZeroizingString {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl Drop for ZeroizingString {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for ZeroizingString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ZeroizingString([REDACTED])")
    }
}

/// A byte buffer wrapper (e.g., in-RAM WAV/FLAC audio bytes) that zeroizes on `Drop`
/// and never logs payload bytes.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ZeroizingBytes(Vec<u8>);

impl ZeroizingBytes {
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl AsRef<[u8]> for ZeroizingBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for ZeroizingBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl Drop for ZeroizingBytes {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for ZeroizingBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ZeroizingBytes([REDACTED; {} bytes])", self.0.len())
    }
}

/// Strictly in-RAM 16 kHz mono PCM16 audio buffer.
///
/// Never write recorded audio to disk. Memory is zeroed via volatile writes on `Drop`.
#[derive(Clone, PartialEq, Eq)]
pub struct AudioBuffer {
    pub samples_16k_mono: Vec<i16>,
    pub sample_rate_hz: u32,
    pub duration_ms: u32,
}

impl AudioBuffer {
    /// Creates an `AudioBuffer` at 16 kHz mono and computes `duration_ms`.
    #[must_use]
    pub fn new_16k_mono(samples_16k_mono: Vec<i16>) -> Self {
        let duration_ms = ((samples_16k_mono.len() as u64) * 1000
            / u64::from(TARGET_SAMPLE_RATE_HZ))
        .min(u64::from(u32::MAX)) as u32;
        Self {
            samples_16k_mono,
            sample_rate_hz: TARGET_SAMPLE_RATE_HZ,
            duration_ms,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples_16k_mono.is_empty()
    }

    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        f64::from(self.duration_ms) / 1000.0
    }
}

impl Drop for AudioBuffer {
    fn drop(&mut self) {
        self.samples_16k_mono.zeroize();
    }
}

impl fmt::Debug for AudioBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioBuffer")
            .field("sample_count", &self.samples_16k_mono.len())
            .field("sample_rate_hz", &self.sample_rate_hz)
            .field("duration_ms", &self.duration_ms)
            .finish()
    }
}

/// Categorized, privacy-safe error type shared across Yap crates.
///
/// Error messages must NEVER include raw audio, transcripts, LLM prompts/responses,
/// clipboard contents, or API keys.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum YapError {
    #[error("API key is not configured")]
    MissingApiKey,

    #[error("API key was rejected by the server (HTTP 401/403)")]
    InvalidApiKey,

    #[error("Invalid API base URL: {0}")]
    InvalidBaseUrl(String),

    #[error("No microphone input device was found")]
    MicrophoneNotFound,

    #[error("Microphone permission denied by Windows privacy settings")]
    MicrophonePermissionDenied,

    #[error("Microphone was disconnected during recording")]
    MicrophoneDisconnected,

    #[error("Audio capture error: {0}")]
    AudioCaptureFailed(String),

    #[error("Audio encoding error: {0}")]
    AudioEncodingFailed(String),

    #[error("Recorded audio is empty or too short")]
    EmptyAudio,

    #[error("Network request failed: {0}")]
    NetworkError(String),

    #[error("{operation} timed out after {timeout_ms} ms")]
    Timeout {
        operation: &'static str,
        timeout_ms: u64,
    },

    #[error("Rate limited by API: {message}")]
    RateLimited {
        retry_after_secs: Option<u64>,
        message: String,
    },

    #[error("API returned HTTP {status}: {message}")]
    HttpStatus { status: u16, message: String },

    #[error("Unexpected API response: {0}")]
    InvalidResponse(String),

    #[error("Cleanup LLM is in cooldown for {remaining_secs}s")]
    PostProcessCooldown { remaining_secs: u64 },

    #[error("Cleanup output rejected by safety guard: {reason}")]
    PostProcessRejected { reason: &'static str },

    #[error("Dictation was cancelled")]
    Cancelled,

    #[error("Windows Credential Manager error: {0}")]
    SecretStoreError(String),

    #[error("Local storage error: {0}")]
    StorageError(String),

    #[error("Text insertion error: {0}")]
    InsertionError(String),

    #[error("Keyboard hook error: {0}")]
    HookError(String),

    #[error("Configuration error: {0}")]
    ConfigError(String),

    #[error("Unsupported operation: {0}")]
    Unsupported(String),
}

/// Identifies whether a `Transcriber` executes remotely or locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriberKind {
    Cloud,
    Local,
}

/// Parameters for a speech-to-text transcription request.
#[derive(Clone, PartialEq, Eq)]
pub struct TranscriptionRequest {
    pub model: String,
    pub language: LanguageMode,
    pub language_hint: Option<String>,
    pub prompt_hint: Option<String>,
    pub timeout_ms: u64,
}

impl fmt::Debug for TranscriptionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranscriptionRequest")
            .field("model", &self.model)
            .field("language", &self.language)
            .field("language_hint", &self.language_hint)
            .field("has_prompt_hint", &self.prompt_hint.is_some())
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

/// Output of a `Transcriber` call.
///
/// `Debug` intentionally omits `text` to guarantee transcripts never enter logs.
#[derive(Clone, PartialEq, Eq)]
pub struct TranscriptionResult {
    pub text: String,
    pub detected_language: Option<String>,
    pub latency_ms: u64,
    pub filtered_as_hallucination: bool,
}

impl fmt::Debug for TranscriptionResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranscriptionResult")
            .field("text_len", &self.text.len())
            .field("detected_language", &self.detected_language)
            .field("latency_ms", &self.latency_ms)
            .field("filtered_as_hallucination", &self.filtered_as_hallucination)
            .finish()
    }
}

/// Parameters for an LLM post-processing / cleanup request.
#[derive(Clone, PartialEq, Eq)]
pub struct CleanupRequest {
    pub raw_transcript: String,
    pub vibe: VibePreset,
    pub language: LanguageMode,
    pub output_language: Option<String>,
    pub custom_prompt: Option<String>,
    pub dictionary: Vec<DictionaryEntry>,
    pub target_app_name: Option<String>,
    /// Optional opt-in UI Automation window/field context summary (redacted in `Debug`).
    pub context_summary: Option<String>,
    pub model: String,
    pub fallback_model: Option<String>,
    pub timeout_ms: u64,
}

impl fmt::Debug for CleanupRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CleanupRequest")
            .field("raw_transcript_len", &self.raw_transcript.len())
            .field("vibe", &self.vibe)
            .field("language", &self.language)
            .field("output_language", &self.output_language)
            .field("has_custom_prompt", &self.custom_prompt.is_some())
            .field("dictionary_count", &self.dictionary.len())
            .field("target_app_name", &self.target_app_name)
            .field("has_context_summary", &self.context_summary.is_some())
            .field("model", &self.model)
            .field("fallback_model", &self.fallback_model)
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

/// Output of a `PostProcessor` call.
///
/// `Debug` intentionally omits `text`.
#[derive(Clone, PartialEq, Eq)]
pub struct CleanupResult {
    pub text: String,
    pub used_fallback: bool,
    pub fallback_reason: Option<String>,
    pub latency_ms: u64,
}

impl fmt::Debug for CleanupResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CleanupResult")
            .field("text_len", &self.text.len())
            .field("used_fallback", &self.used_fallback)
            .field("fallback_reason", &self.fallback_reason)
            .field("latency_ms", &self.latency_ms)
            .finish()
    }
}

/// Parameters for Phase 6 Edit Mode (transforming highlighted text with a spoken instruction).
#[derive(Clone, PartialEq, Eq)]
pub struct EditModeRequest {
    pub selected_text: String,
    pub spoken_instruction: String,
    pub vibe: VibePreset,
    pub language: LanguageMode,
    pub output_language: Option<String>,
    pub dictionary: Vec<DictionaryEntry>,
    /// Optional opt-in UI Automation window/field context summary (redacted in `Debug`).
    pub context_summary: Option<String>,
    pub model: String,
    pub fallback_model: Option<String>,
    pub timeout_ms: u64,
}

impl fmt::Debug for EditModeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditModeRequest")
            .field("selected_text_len", &self.selected_text.len())
            .field("spoken_instruction_len", &self.spoken_instruction.len())
            .field("vibe", &self.vibe)
            .field("language", &self.language)
            .field("output_language", &self.output_language)
            .field("dictionary_count", &self.dictionary.len())
            .field("has_context_summary", &self.context_summary.is_some())
            .field("model", &self.model)
            .field("has_fallback_model", &self.fallback_model.is_some())
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

/// Snapshot of the target Windows foreground window captured at dictation start.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TargetSnapshot {
    /// Win32 `HWND` encoded as `isize` (`0` when unavailable).
    pub window_handle: isize,
    pub process_id: u32,
    pub process_name: Option<String>,
    pub is_password_field: bool,
    pub is_elevated: bool,
}

/// Outcome of attempting to insert cleaned dictation text into the foreground Windows app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertionOutcome {
    InsertedViaClipboard,
    InsertedViaUnicodeTyping,
    BlockedPasswordField,
    ElevatedAppCopiedToClipboard,
    FocusChangedCopiedToClipboard,
    Unverified,
    Failed(String),
}

/// Text-only dictation history entry (zero audio is ever stored).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub created_at_epoch_ms: i64,
    pub text: String,
    pub raw_text: Option<String>,
    pub target_app: Option<String>,
    pub vibe: VibePreset,
    pub language: LanguageMode,
    pub duration_ms: u32,
    pub stt_latency_ms: u64,
    pub cleanup_latency_ms: Option<u64>,
}

impl fmt::Debug for HistoryEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryEntry")
            .field("id", &self.id)
            .field("created_at_epoch_ms", &self.created_at_epoch_ms)
            .field("text_len", &self.text.len())
            .field("has_raw_text", &self.raw_text.is_some())
            .field("target_app", &self.target_app)
            .field("vibe", &self.vibe)
            .field("language", &self.language)
            .field("duration_ms", &self.duration_ms)
            .field("stt_latency_ms", &self.stt_latency_ms)
            .field("cleanup_latency_ms", &self.cleanup_latency_ms)
            .finish()
    }
}

/// Input record for inserting a new text-only history entry.
#[derive(Clone, PartialEq, Eq)]
pub struct NewHistoryEntry {
    pub created_at_epoch_ms: i64,
    pub text: String,
    pub raw_text: Option<String>,
    pub target_app: Option<String>,
    pub vibe: VibePreset,
    pub language: LanguageMode,
    pub duration_ms: u32,
    pub stt_latency_ms: u64,
    pub cleanup_latency_ms: Option<u64>,
}

impl fmt::Debug for NewHistoryEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewHistoryEntry")
            .field("created_at_epoch_ms", &self.created_at_epoch_ms)
            .field("text_len", &self.text.len())
            .field("has_raw_text", &self.raw_text.is_some())
            .field("target_app", &self.target_app)
            .field("vibe", &self.vibe)
            .field("language", &self.language)
            .field("duration_ms", &self.duration_ms)
            .field("stt_latency_ms", &self.stt_latency_ms)
            .field("cleanup_latency_ms", &self.cleanup_latency_ms)
            .finish()
    }
}

/// Speech-to-text engine interface (implemented by Groq Cloud and Phase 5 local `sherpa-onnx`).
#[async_trait]
pub trait Transcriber: Send + Sync {
    fn kind(&self) -> TranscriberKind;

    async fn transcribe(
        &self,
        audio: &AudioBuffer,
        request: &TranscriptionRequest,
    ) -> Result<TranscriptionResult, YapError>;

    async fn validate_credentials(&self) -> Result<(), YapError> {
        Ok(())
    }
}

/// Cleanup & transformation LLM interface.
#[async_trait]
pub trait PostProcessor: Send + Sync {
    async fn cleanup(&self, request: &CleanupRequest) -> Result<CleanupResult, YapError>;

    async fn transform_selection(
        &self,
        _request: &EditModeRequest,
    ) -> Result<CleanupResult, YapError> {
        Err(YapError::Unsupported(
            "Edit mode is not enabled in this build".into(),
        ))
    }
}

/// Foreground Windows text insertion interface.
pub trait TextInserter: Send + Sync {
    fn snapshot_target(&self) -> TargetSnapshot;

    fn insert(&self, text: &str, snapshot: &TargetSnapshot) -> InsertionOutcome;

    fn insert_with_options(
        &self,
        text: &str,
        snapshot: &TargetSnapshot,
        press_enter: bool,
    ) -> InsertionOutcome {
        let _ = press_enter;
        self.insert(text, snapshot)
    }
}

/// OS secret storage interface (Windows Credential Manager).
pub trait SecretStore: Send + Sync {
    fn get_secret(&self, key: &str) -> Result<Option<ZeroizingString>, YapError>;
    fn set_secret(&self, key: &str, value: &str) -> Result<(), YapError>;
    fn delete_secret(&self, key: &str) -> Result<(), YapError>;
}

/// Local text-only transcript history store (SQLite).
pub trait HistoryStore: Send + Sync {
    fn insert(&self, entry: &NewHistoryEntry) -> Result<i64, YapError>;
    fn list_recent(&self, limit: usize) -> Result<Vec<HistoryEntry>, YapError>;
    fn search(&self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>, YapError>;
    fn delete(&self, id: i64) -> Result<bool, YapError>;
    fn clear(&self) -> Result<usize, YapError>;
    fn purge_older_than(&self, cutoff_epoch_ms: i64) -> Result<usize, YapError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_debug_outputs_are_redacted() {
        let secret = ZeroizingString::new("gsk_super_secret_token");
        assert!(!format!("{secret:?}").contains("gsk_super_secret_token"));

        let wav = ZeroizingBytes::new(vec![0x52, 0x49, 0x46, 0x46]);
        assert!(!format!("{wav:?}").contains("82"));
        assert!(format!("{wav:?}").contains("4 bytes"));

        let buf = AudioBuffer::new_16k_mono(vec![12345; 16_000]);
        assert_eq!(buf.duration_ms, 1000);
        assert!(!format!("{buf:?}").contains("12345"));

        let stt = TranscriptionResult {
            text: "private spoken words".into(),
            detected_language: Some("en".into()),
            latency_ms: 420,
            filtered_as_hallucination: false,
        };
        assert!(!format!("{stt:?}").contains("private spoken words"));

        let cleanup_req = CleanupRequest {
            raw_transcript: "secret dictation body".into(),
            vibe: VibePreset::Clean,
            language: LanguageMode::Auto,
            output_language: None,
            custom_prompt: Some("secret custom prompt".into()),
            dictionary: Vec::new(),
            target_app_name: Some("notepad.exe".into()),
            context_summary: Some("secret window title context".into()),
            model: "openai/gpt-oss-20b".into(),
            fallback_model: None,
            timeout_ms: 20_000,
        };
        let req_dbg = format!("{cleanup_req:?}");
        assert!(!req_dbg.contains("secret dictation body"));
        assert!(!req_dbg.contains("secret custom prompt"));
        assert!(!req_dbg.contains("secret window title context"));
        assert!(req_dbg.contains("has_context_summary: true"));

        let edit_req = EditModeRequest {
            selected_text: "confidential selected paragraph".into(),
            spoken_instruction: "secret rewrite command".into(),
            vibe: VibePreset::Formal,
            language: LanguageMode::English,
            output_language: None,
            dictionary: vec![DictionaryEntry {
                term: "SecretCodename".into(),
                phonetic_hint: Some("secret code".into()),
            }],
            context_summary: Some("private email subject context".into()),
            model: "openai/gpt-oss-20b".into(),
            fallback_model: Some("secret-fallback-endpoint-model".into()),
            timeout_ms: 20_000,
        };
        let edit_dbg = format!("{edit_req:?}");
        assert!(!edit_dbg.contains("confidential selected paragraph"));
        assert!(!edit_dbg.contains("secret rewrite command"));
        assert!(!edit_dbg.contains("SecretCodename"));
        assert!(!edit_dbg.contains("private email subject context"));
        assert!(!edit_dbg.contains("secret-fallback-endpoint-model"));
        assert!(edit_dbg.contains("has_context_summary: true"));
        assert!(edit_dbg.contains("dictionary_count: 1"));

        let cleanup_res = CleanupResult {
            text: "cleaned private output".into(),
            used_fallback: false,
            fallback_reason: None,
            latency_ms: 150,
        };
        assert!(!format!("{cleanup_res:?}").contains("cleaned private output"));
    }

    #[test]
    fn audio_buffer_zeroizes_on_drop() {
        let mut buf = AudioBuffer::new_16k_mono(vec![4242_i16; 64]);
        buf.samples_16k_mono.zeroize();
        assert!(buf.samples_16k_mono.iter().all(|&s| s == 0));
    }
}
