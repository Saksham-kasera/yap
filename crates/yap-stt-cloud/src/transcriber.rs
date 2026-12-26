//! Cloud speech-to-text client (`GroqTranscriber`) for Groq and OpenAI-compatible APIs.
//!
//! Privacy invariant: Audio is encoded strictly in RAM, uploaded over HTTPS (or loopback HTTP
//! for local servers/mocks), and zeroed on drop. Never logs audio, transcripts, or API keys.

use std::fmt;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use reqwest::multipart::{Form, Part};
use reqwest::Client;
use tokio::sync::watch;
use yap_core::config::normalize_base_url;
use yap_core::identity::{DEFAULT_GROQ_BASE_URL, DEFAULT_STT_MODEL};
use yap_core::prompts::ModelConfiguration;
use yap_core::traits::{
    AudioBuffer, Transcriber, TranscriberKind, TranscriptionRequest, TranscriptionResult, YapError,
    ZeroizingString,
};
use yap_core::transcript::TranscriptionResponseParser;

use crate::http::{
    build_http_client, classify_reqwest_error, extract_host, friendly_http_message,
    parse_retry_after_secs,
};
use crate::wav::encode_pcm16_wav_in_ram;

/// Default transcription request timeout (20 seconds).
pub const DEFAULT_TRANSCRIPTION_TIMEOUT_MS: u64 = 20_000;

/// Default API key validation (`GET /models`) timeout (10 seconds).
pub const DEFAULT_KEY_VALIDATION_TIMEOUT_MS: u64 = 10_000;

/// Maximum configurable timeout (24 hours, matching `ConfiguredTimeout::MAXIMUM_SECONDS`).
const MAX_TIMEOUT_MS: u64 = 86_400_000;

/// Configuration for `GroqTranscriber`.
///
/// `Debug` redacts `api_key`.
#[derive(Clone)]
pub struct GroqTranscriberConfig {
    pub api_key: ZeroizingString,
    pub base_url: String,
    pub default_timeout_ms: u64,
}

impl GroqTranscriberConfig {
    #[must_use]
    pub fn new(api_key: impl Into<ZeroizingString>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: DEFAULT_GROQ_BASE_URL.to_owned(),
            default_timeout_ms: DEFAULT_TRANSCRIPTION_TIMEOUT_MS,
        }
    }

    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.default_timeout_ms = timeout_ms;
        self
    }
}

impl fmt::Debug for GroqTranscriberConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroqTranscriberConfig")
            .field("api_key", &"[REDACTED]")
            .field("base_url", &self.base_url)
            .field("default_timeout_ms", &self.default_timeout_ms)
            .finish()
    }
}

/// Groq / OpenAI-compatible Cloud STT client implementing `yap_core::traits::Transcriber`.
pub struct GroqTranscriber {
    config: GroqTranscriberConfig,
    client: Client,
}

impl fmt::Debug for GroqTranscriber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroqTranscriber")
            .field("base_url", &self.config.base_url)
            .field("default_timeout_ms", &self.config.default_timeout_ms)
            .finish()
    }
}

impl GroqTranscriber {
    /// Creates a new `GroqTranscriber` with a dedicated `native-tls` + HTTP/2 client.
    ///
    /// Rejects non-HTTPS remote base URLs (allows `http://127.0.0.1`, `http://localhost`,
    /// and `http://[::1]` for local mocks and self-hosted servers).
    pub fn new(config: GroqTranscriberConfig) -> Result<Self, YapError> {
        let client = build_http_client()?;
        Self::with_client(config, client)
    }

    /// Creates a `GroqTranscriber` reusing an existing `reqwest::Client` connection pool.
    pub fn with_client(
        mut config: GroqTranscriberConfig,
        client: Client,
    ) -> Result<Self, YapError> {
        config.base_url = normalize_base_url(&config.base_url)?;
        if config.default_timeout_ms == 0 {
            config.default_timeout_ms = DEFAULT_TRANSCRIPTION_TIMEOUT_MS;
        }
        Ok(Self { config, client })
    }

    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.config.base_url
    }

    /// Selects `"verbose_json"` for Whisper models that expose segment `no_speech_prob`
    /// metadata (`whisper-1`, `whisper-large-v3`, `whisper-large-v3-turbo`), else `"json"`.
    #[must_use]
    pub fn response_format_for_model(model: &str) -> &'static str {
        if ModelConfiguration::uses_verbose_json_transcription(model) {
            "verbose_json"
        } else {
            "json"
        }
    }

    /// Transcribes an in-RAM audio buffer while honoring a cooperative cancellation watch channel.
    pub async fn transcribe_with_cancel(
        &self,
        audio: &AudioBuffer,
        request: &TranscriptionRequest,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<TranscriptionResult, YapError> {
        if *cancel.borrow() {
            return Err(YapError::Cancelled);
        }

        let fut = self.transcribe_inner(audio, request);
        tokio::select! {
            result = fut => result,
            () = wait_for_cancel(cancel) => Err(YapError::Cancelled),
        }
    }

    async fn transcribe_inner(
        &self,
        audio: &AudioBuffer,
        request: &TranscriptionRequest,
    ) -> Result<TranscriptionResult, YapError> {
        let api_key = self.config.api_key.as_str().trim();
        if api_key.is_empty() {
            return Err(YapError::MissingApiKey);
        }

        let start = Instant::now();
        let wav_bytes = encode_pcm16_wav_in_ram(audio)?;

        let model = {
            let trimmed = request.model.trim();
            if trimmed.is_empty() {
                DEFAULT_STT_MODEL
            } else {
                trimmed
            }
        };
        let response_format = Self::response_format_for_model(model);
        let language = request
            .language_hint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| request.language.stt_language_hint());

        let file_part = Part::bytes(wav_bytes.as_slice().to_vec())
            .file_name("audio.wav")
            .mime_str("audio/wav")
            .map_err(|_| YapError::AudioEncodingFailed("Invalid WAV MIME type".into()))?;
        // Zeroize our local encoded WAV buffer immediately now that the multipart part owns its copy.
        drop(wav_bytes);

        let mut form = Form::new()
            .text("model", model.to_owned())
            .text("response_format", response_format.to_owned());

        if let Some(lang) = language {
            form = form.text("language", lang.to_owned());
        }
        if let Some(prompt_hint) = request
            .prompt_hint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            form = form.text("prompt", prompt_hint.to_owned());
        }
        form = form.part("file", file_part);

        let timeout_ms = clamp_timeout_ms(
            if request.timeout_ms > 0 {
                request.timeout_ms
            } else {
                self.config.default_timeout_ms
            },
            DEFAULT_TRANSCRIPTION_TIMEOUT_MS,
        );

        let url = format!("{}/audio/transcriptions", self.config.base_url);
        let host = extract_host(&self.config.base_url);

        let send_and_read = async {
            let response = self
                .client
                .post(&url)
                .bearer_auth(api_key)
                .multipart(form)
                .send()
                .await
                .map_err(|err| {
                    if err.is_timeout() {
                        YapError::Timeout {
                            operation: "Transcription",
                            timeout_ms,
                        }
                    } else {
                        YapError::NetworkError(classify_reqwest_error(&err))
                    }
                })?;

            let status = response.status().as_u16();
            if status != 200 {
                if status == 429 {
                    let retry_after_secs = parse_retry_after_secs(response.headers());
                    return Err(YapError::RateLimited {
                        retry_after_secs,
                        message: friendly_http_message(429, host),
                    });
                }
                return Err(YapError::HttpStatus {
                    status,
                    message: friendly_http_message(status, host),
                });
            }

            let body = response
                .bytes()
                .await
                .map_err(|err| YapError::NetworkError(classify_reqwest_error(&err)))?;
            Ok(body)
        };

        let body = tokio::time::timeout(Duration::from_millis(timeout_ms), send_and_read)
            .await
            .map_err(|_| YapError::Timeout {
                operation: "Transcription",
                timeout_ms,
            })??;

        let parsed = TranscriptionResponseParser::parse_detailed(&body)?;
        let latency_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);

        Ok(TranscriptionResult {
            text: parsed.text,
            detected_language: parsed.detected_language,
            latency_ms,
            filtered_as_hallucination: parsed.filtered_as_hallucination,
        })
    }
}

#[async_trait]
impl Transcriber for GroqTranscriber {
    fn kind(&self) -> TranscriberKind {
        TranscriberKind::Cloud
    }

    async fn transcribe(
        &self,
        audio: &AudioBuffer,
        request: &TranscriptionRequest,
    ) -> Result<TranscriptionResult, YapError> {
        self.transcribe_inner(audio, request).await
    }

    async fn validate_credentials(&self) -> Result<(), YapError> {
        validate_api_key_with_client(
            &self.client,
            self.config.api_key.as_str(),
            &self.config.base_url,
            DEFAULT_KEY_VALIDATION_TIMEOUT_MS,
        )
        .await
    }
}

/// Validates an API key against `GET {base_url}/models` using the default 10-second timeout.
pub async fn validate_api_key(api_key: &str, base_url: &str) -> Result<(), YapError> {
    validate_api_key_with_timeout(api_key, base_url, DEFAULT_KEY_VALIDATION_TIMEOUT_MS).await
}

/// Validates an API key against `GET {base_url}/models` with an explicit timeout in milliseconds.
pub async fn validate_api_key_with_timeout(
    api_key: &str,
    base_url: &str,
    timeout_ms: u64,
) -> Result<(), YapError> {
    let client = build_http_client()?;
    validate_api_key_with_client(&client, api_key, base_url, timeout_ms).await
}

async fn validate_api_key_with_client(
    client: &Client,
    api_key: &str,
    base_url: &str,
    timeout_ms: u64,
) -> Result<(), YapError> {
    let trimmed_key = api_key.trim();
    if trimmed_key.is_empty() {
        return Err(YapError::MissingApiKey);
    }

    let normalized_base = normalize_base_url(base_url)?;
    let host = extract_host(&normalized_base);
    let url = format!("{normalized_base}/models");
    let effective_timeout_ms = clamp_timeout_ms(timeout_ms, DEFAULT_KEY_VALIDATION_TIMEOUT_MS);

    let send_fut = async {
        let response = client
            .get(&url)
            .bearer_auth(trimmed_key)
            .send()
            .await
            .map_err(|err| {
                if err.is_timeout() {
                    YapError::Timeout {
                        operation: "API key validation",
                        timeout_ms: effective_timeout_ms,
                    }
                } else {
                    YapError::NetworkError(classify_reqwest_error(&err))
                }
            })?;

        let status = response.status().as_u16();
        match status {
            200 => Ok(()),
            401 | 403 => Err(YapError::InvalidApiKey),
            429 => Err(YapError::RateLimited {
                retry_after_secs: parse_retry_after_secs(response.headers()),
                message: friendly_http_message(429, host),
            }),
            other => Err(YapError::HttpStatus {
                status: other,
                message: friendly_http_message(other, host),
            }),
        }
    };

    tokio::time::timeout(Duration::from_millis(effective_timeout_ms), send_fut)
        .await
        .map_err(|_| YapError::Timeout {
            operation: "API key validation",
            timeout_ms: effective_timeout_ms,
        })?
}

async fn wait_for_cancel(cancel: &mut watch::Receiver<bool>) {
    loop {
        if *cancel.borrow() {
            return;
        }
        if cancel.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

fn clamp_timeout_ms(timeout_ms: u64, default_ms: u64) -> u64 {
    if timeout_ms == 0 {
        default_ms
    } else {
        timeout_ms.min(MAX_TIMEOUT_MS)
    }
}
