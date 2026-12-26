//! Cloud STT (Groq / OpenAI-compatible) and Cleanup LLM client for Yap.
//!
//! Privacy invariants:
//! - Audio is encoded and uploaded strictly from RAM (zero disk writes).
//! - Zero telemetry and zero logging of audio, transcripts, prompts, or API keys.
//! - HTTPS is enforced for all non-loopback custom base URLs.

pub mod http;
pub mod post_processor;
pub mod transcriber;
pub mod wav;

pub use http::{build_http_client, extract_host, friendly_http_message};
pub use post_processor::{
    GroqPostProcessor, GroqPostProcessorConfig, DEFAULT_MAX_COMPLETION_TOKENS,
    DEFAULT_POST_PROCESS_TIMEOUT_MS,
};
pub use transcriber::{
    validate_api_key, validate_api_key_with_timeout, GroqTranscriber, GroqTranscriberConfig,
    DEFAULT_KEY_VALIDATION_TIMEOUT_MS, DEFAULT_TRANSCRIPTION_TIMEOUT_MS,
};
pub use wav::encode_pcm16_wav_in_ram;
