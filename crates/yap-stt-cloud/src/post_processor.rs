//! Cloud cleanup LLM client (`GroqPostProcessor`) for Groq and OpenAI-compatible APIs.
//!
//! Privacy & reliability invariants:
//! - Zero logging of transcripts, prompts, LLM responses, or API keys.
//! - Uses randomized nonce delimiter prompts from `yap_core::prompts`.
//! - Runs `TranscriptOutputSanitizer` guards (prompt-echo, instruction-execution, empty-cleanup)
//!   and `LLMCooldownManager` 429 circuit breaker.
//! - Gracefully falls back to the raw transcript on timeout, HTTP/network error, cooldown,
//!   or guard rejection so dictated speech is never lost.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use yap_core::config::{normalize_base_url, LanguageMode, VibePreset};
use yap_core::identity::{DEFAULT_GROQ_BASE_URL, DEFAULT_LLM_MODEL};
use yap_core::prompts::{
    build_cleanup_user_message_with_context, build_edit_mode_messages,
    build_script_correction_prompt, CleanupPromptBundle, CleanupPromptInput, LLMCooldownManager,
    ModelConfig, ModelConfiguration, PromptBuilder, TemperatureCapabilityCache,
};
use yap_core::traits::{
    CleanupRequest, CleanupResult, EditModeRequest, PostProcessor, YapError, ZeroizingString,
};
use yap_core::transcript::{has_unexpected_devanagari, TranscriptOutputSanitizer};

use crate::http::{
    build_http_client, extract_host, extract_rate_limit_headers, friendly_http_message,
};

/// Default cleanup LLM request timeout (20 seconds).
pub const DEFAULT_POST_PROCESS_TIMEOUT_MS: u64 = 20_000;

/// Default `max_completion_tokens` sent to chat completions.
pub const DEFAULT_MAX_COMPLETION_TOKENS: u32 = 4096;

/// Maximum configurable timeout (24 hours, matching `ConfiguredTimeout::MAXIMUM_SECONDS`).
const MAX_TIMEOUT_MS: u64 = 86_400_000;

/// Configuration for `GroqPostProcessor`.
///
/// `Debug` redacts `api_key`.
#[derive(Clone)]
pub struct GroqPostProcessorConfig {
    pub api_key: ZeroizingString,
    pub base_url: String,
    pub default_model: String,
    pub default_fallback_model: Option<String>,
    pub default_timeout_ms: u64,
    pub instruction_execution_guard_enabled: bool,
}

impl GroqPostProcessorConfig {
    #[must_use]
    pub fn new(api_key: impl Into<ZeroizingString>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: DEFAULT_GROQ_BASE_URL.to_owned(),
            default_model: DEFAULT_LLM_MODEL.to_owned(),
            default_fallback_model: None,
            default_timeout_ms: DEFAULT_POST_PROCESS_TIMEOUT_MS,
            instruction_execution_guard_enabled: true,
        }
    }

    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    #[must_use]
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.default_model = model.into();
        self
    }

    #[must_use]
    pub fn with_fallback_model(mut self, model: impl Into<String>) -> Self {
        self.default_fallback_model = Some(model.into());
        self
    }

    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.default_timeout_ms = timeout_ms;
        self
    }
}

impl fmt::Debug for GroqPostProcessorConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroqPostProcessorConfig")
            .field("api_key", &"[REDACTED]")
            .field("base_url", &self.base_url)
            .field("default_model", &self.default_model)
            .field("default_fallback_model", &self.default_fallback_model)
            .field("default_timeout_ms", &self.default_timeout_ms)
            .field(
                "instruction_execution_guard_enabled",
                &self.instruction_execution_guard_enabled,
            )
            .finish()
    }
}

/// Groq / OpenAI-compatible Cloud Cleanup LLM client implementing `yap_core::traits::PostProcessor`.
pub struct GroqPostProcessor {
    config: GroqPostProcessorConfig,
    client: Client,
    cooldowns: Arc<Mutex<LLMCooldownManager>>,
    temperature_cache: Arc<Mutex<TemperatureCapabilityCache>>,
}

impl fmt::Debug for GroqPostProcessor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroqPostProcessor")
            .field("base_url", &self.config.base_url)
            .field("default_model", &self.config.default_model)
            .field("default_timeout_ms", &self.config.default_timeout_ms)
            .finish()
    }
}

#[derive(Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Deserialize)]
struct ChatMessage {
    content: Option<String>,
}

enum AttemptOutcome {
    Cleaned(String),
    PromptEchoFallback,
    RetryableFallback(&'static str),
    TerminalFallback(String),
}

impl GroqPostProcessor {
    /// Creates a new `GroqPostProcessor` with a dedicated `native-tls` + HTTP/2 client.
    ///
    /// Rejects non-HTTPS remote base URLs (allows `http://127.0.0.1`, `http://localhost`,
    /// and `http://[::1]` for local mocks and self-hosted servers).
    pub fn new(config: GroqPostProcessorConfig) -> Result<Self, YapError> {
        let client = build_http_client()?;
        Self::with_client(config, client)
    }

    /// Creates a `GroqPostProcessor` reusing an existing `reqwest::Client` connection pool.
    pub fn with_client(
        mut config: GroqPostProcessorConfig,
        client: Client,
    ) -> Result<Self, YapError> {
        config.base_url = normalize_base_url(&config.base_url)?;
        if config.default_model.trim().is_empty() {
            config.default_model = DEFAULT_LLM_MODEL.to_owned();
        }
        if config.default_timeout_ms == 0 {
            config.default_timeout_ms = DEFAULT_POST_PROCESS_TIMEOUT_MS;
        }
        Ok(Self {
            config,
            client,
            cooldowns: Arc::new(Mutex::new(LLMCooldownManager::new())),
            temperature_cache: Arc::new(Mutex::new(TemperatureCapabilityCache::new())),
        })
    }

    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.config.base_url
    }

    /// Returns whether the specified model is currently suppressed by a 429 cooldown.
    pub async fn is_model_in_cooldown(&self, model: &str) -> bool {
        let now = now_epoch_secs();
        let mut guard = self.cooldowns.lock().await;
        guard.is_in_cooldown(model, now)
    }

    /// Returns whether `temperature` is currently cached as unsupported for `model` on this base URL.
    pub async fn is_temperature_omitted_for_model(&self, model: &str) -> bool {
        let model_cfg = ModelConfiguration::config_for(model);
        let cache_key = self.temperature_cache_key(model, &model_cfg);
        let now = now_epoch_secs();
        let guard = self.temperature_cache.lock().await;
        guard.should_omit_temperature(&cache_key, now)
    }

    fn temperature_cache_key(&self, model: &str, model_cfg: &ModelConfig) -> String {
        let max_tokens = model_cfg
            .max_completion_tokens
            .unwrap_or(DEFAULT_MAX_COMPLETION_TOKENS);
        let option_signature = format!(
            "max={max_tokens};effort={};inc={}",
            model_cfg.reasoning_effort.unwrap_or("none"),
            model_cfg
                .include_reasoning
                .map_or("none", |b| if b { "true" } else { "false" })
        );
        TemperatureCapabilityCache::cache_key(&self.config.base_url, model, &option_signature)
    }

    async fn send_chat_request(
        &self,
        url: &str,
        api_key: &str,
        payload: &Value,
    ) -> Result<reqwest::Response, AttemptOutcome> {
        self.client
            .post(url)
            .bearer_auth(api_key)
            .json(payload)
            .send()
            .await
            .map_err(|err| {
                if err.is_timeout() {
                    AttemptOutcome::TerminalFallback("timeout".to_owned())
                } else {
                    AttemptOutcome::TerminalFallback("network_error".to_owned())
                }
            })
    }

    async fn call_chat_completion(
        &self,
        model: &str,
        bundle: &CleanupPromptBundle,
    ) -> Result<String, AttemptOutcome> {
        let api_key = self.config.api_key.as_str().trim();
        let model_cfg = ModelConfiguration::config_for(model);
        let cache_key = self.temperature_cache_key(model, &model_cfg);

        let omit_temperature = {
            let now = now_epoch_secs();
            let guard = self.temperature_cache.lock().await;
            guard.should_omit_temperature(&cache_key, now)
        };

        let mut payload = json!({
            "model": model,
            "max_completion_tokens": model_cfg
                .max_completion_tokens
                .unwrap_or(DEFAULT_MAX_COMPLETION_TOKENS),
            "messages": [
                {
                    "role": "system",
                    "content": bundle.system_prompt
                },
                {
                    "role": "user",
                    "content": bundle.user_prompt
                }
            ]
        });

        if !omit_temperature {
            payload["temperature"] = json!(0.0);
        }
        if let Some(effort) = model_cfg.reasoning_effort {
            payload["reasoning_effort"] = Value::String(effort.to_owned());
        }
        if let Some(include_reasoning) = model_cfg.include_reasoning {
            payload["include_reasoning"] = Value::Bool(include_reasoning);
        }

        let url = format!("{}/chat/completions", self.config.base_url);
        let mut response = self.send_chat_request(&url, api_key, &payload).await?;
        let mut status = response.status().as_u16();

        // Ported from `LLMAPITransport.swift`: if a model rejects `temperature: 0.0` with HTTP 400,
        // cache its capability (7-day TTL, hashed key without API keys) and retry ONCE without it.
        if status == 400 && !omit_temperature {
            let body_text = response.text().await.unwrap_or_default();
            if TemperatureCapabilityCache::is_temperature_unsupported_error(status, &body_text) {
                {
                    let now = now_epoch_secs();
                    let mut guard = self.temperature_cache.lock().await;
                    guard.record_temperature_unsupported(cache_key, now);
                }
                if let Some(obj) = payload.as_object_mut() {
                    obj.remove("temperature");
                }
                response = self.send_chat_request(&url, api_key, &payload).await?;
                status = response.status().as_u16();
            } else {
                return Err(AttemptOutcome::TerminalFallback(
                    "http_error_400".to_owned(),
                ));
            }
        }

        if status == 429 {
            let rl_headers = extract_rate_limit_headers(response.headers());
            let cooldown = LLMCooldownManager::rate_limit_cooldown_from_headers(&rl_headers);
            let now = now_epoch_secs();
            {
                let mut guard = self.cooldowns.lock().await;
                guard.set_cooldown(model, cooldown.seconds, cooldown.is_daily, now);
            }
            return Err(AttemptOutcome::RetryableFallback("rate_limited"));
        }

        if status != 200 {
            return Err(AttemptOutcome::TerminalFallback(format!(
                "http_error_{status}"
            )));
        }

        let parsed: ChatCompletionResponse = response
            .json()
            .await
            .map_err(|_| AttemptOutcome::TerminalFallback("invalid_response".to_owned()))?;

        let raw_content = parsed
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .ok_or_else(|| AttemptOutcome::TerminalFallback("invalid_response".to_owned()))?;

        let content = if model_cfg.should_strip_think_tags {
            TranscriptOutputSanitizer::strip_think_tags(&raw_content)
        } else {
            raw_content
        };

        if content.trim().is_empty() {
            return Err(AttemptOutcome::RetryableFallback("empty_output"));
        }

        Ok(content)
    }

    async fn try_script_correction(
        &self,
        model: &str,
        language: LanguageMode,
        pass_one_text: &str,
        effective_output_lang: &str,
    ) -> Option<String> {
        let nonce = PromptBuilder::generate_nonce();
        let script_bundle = build_script_correction_prompt(language, &nonce, pass_one_text);
        let content = self
            .call_chat_completion(model, &script_bundle)
            .await
            .ok()?;

        if TranscriptOutputSanitizer::echoes_prompt(
            &content,
            pass_one_text,
            &[
                script_bundle.system_prompt.as_str(),
                script_bundle.user_prompt.as_str(),
            ],
        ) {
            return None;
        }

        let sanitized = TranscriptOutputSanitizer::post_processed_transcript(&content);
        if sanitized.trim().is_empty() {
            return None;
        }

        if self.config.instruction_execution_guard_enabled
            && TranscriptOutputSanitizer::appears_to_have_executed_instruction(
                pass_one_text,
                &sanitized,
                effective_output_lang,
            )
        {
            return None;
        }

        Some(sanitized)
    }

    async fn attempt_cleanup(
        &self,
        model: &str,
        bundle: &CleanupPromptBundle,
        raw_trimmed: &str,
        request: &CleanupRequest,
        is_verbatim_translation: bool,
    ) -> AttemptOutcome {
        let content = match self.call_chat_completion(model, bundle).await {
            Ok(c) => c,
            Err(outcome) => return outcome,
        };

        if TranscriptOutputSanitizer::echoes_prompt(
            &content,
            raw_trimmed,
            &[bundle.system_prompt.as_str(), bundle.user_prompt.as_str()],
        ) {
            return AttemptOutcome::PromptEchoFallback;
        }

        let sanitized = if is_verbatim_translation {
            TranscriptOutputSanitizer::verbatim_translation(&content)
        } else {
            TranscriptOutputSanitizer::post_processed_transcript(&content)
        };

        if sanitized.is_empty()
            && TranscriptOutputSanitizer::should_distrust_empty_cleanup(raw_trimmed)
        {
            return AttemptOutcome::RetryableFallback("empty_cleanup_rejected");
        }

        let effective_output_lang = if request.language == LanguageMode::HinglishToEnglish {
            "English"
        } else {
            request.output_language.as_deref().unwrap_or("")
        };

        if !is_verbatim_translation
            && self.config.instruction_execution_guard_enabled
            && TranscriptOutputSanitizer::appears_to_have_executed_instruction(
                raw_trimmed,
                &sanitized,
                effective_output_lang,
            )
        {
            return AttemptOutcome::RetryableFallback("instruction_execution_rejected");
        }

        // Devanagari -> Latin script-correction retry (one focused pass when unexpected
        // Devanagari leaked into English, HinglishRoman, or HinglishToEnglish output).
        if !sanitized.is_empty() && has_unexpected_devanagari(request.language, &sanitized) {
            if let Some(corrected) = self
                .try_script_correction(model, request.language, &sanitized, effective_output_lang)
                .await
            {
                return AttemptOutcome::Cleaned(corrected);
            }
        }

        AttemptOutcome::Cleaned(sanitized)
    }

    async fn attempt_edit(
        &self,
        model: &str,
        bundle: &CleanupPromptBundle,
        echo_baseline: &str,
    ) -> AttemptOutcome {
        let content = match self.call_chat_completion(model, bundle).await {
            Ok(c) => c,
            Err(outcome) => return outcome,
        };

        if TranscriptOutputSanitizer::echoes_prompt(
            &content,
            echo_baseline,
            &[bundle.system_prompt.as_str(), bundle.user_prompt.as_str()],
        ) {
            return AttemptOutcome::PromptEchoFallback;
        }

        let sanitized = TranscriptOutputSanitizer::command_mode_transcript(&content);
        if sanitized.trim().is_empty() {
            return AttemptOutcome::RetryableFallback("empty_output");
        }

        AttemptOutcome::Cleaned(sanitized)
    }

    fn edit_outcome_to_result(
        &self,
        outcome: AttemptOutcome,
        timeout_ms: u64,
        start: Instant,
    ) -> Result<CleanupResult, YapError> {
        let host = extract_host(&self.config.base_url);
        match outcome {
            AttemptOutcome::Cleaned(text) => Ok(CleanupResult {
                text,
                used_fallback: false,
                fallback_reason: None,
                latency_ms: elapsed_ms(start),
            }),
            AttemptOutcome::PromptEchoFallback => Err(YapError::PostProcessRejected {
                reason: "prompt_echo_rejected",
            }),
            AttemptOutcome::RetryableFallback("rate_limited") => Err(YapError::RateLimited {
                retry_after_secs: None,
                message: friendly_http_message(429, host),
            }),
            AttemptOutcome::RetryableFallback(reason) => {
                Err(YapError::PostProcessRejected { reason })
            }
            AttemptOutcome::TerminalFallback(reason) => {
                if reason == "timeout" {
                    Err(YapError::Timeout {
                        operation: "Edit mode transform",
                        timeout_ms,
                    })
                } else if reason == "network_error" {
                    Err(YapError::NetworkError("Edit mode request failed".into()))
                } else if reason == "invalid_response" {
                    Err(YapError::InvalidResponse(
                        "Edit mode returned an invalid response".into(),
                    ))
                } else if let Some(status) = reason
                    .strip_prefix("http_error_")
                    .and_then(|s| s.parse::<u16>().ok())
                {
                    Err(YapError::HttpStatus {
                        status,
                        message: friendly_http_message(status, host),
                    })
                } else {
                    Err(YapError::NetworkError(reason))
                }
            }
        }
    }
}

#[async_trait]
impl PostProcessor for GroqPostProcessor {
    async fn cleanup(&self, request: &CleanupRequest) -> Result<CleanupResult, YapError> {
        let start = Instant::now();
        let raw_trimmed = request.raw_transcript.trim();
        if raw_trimmed.is_empty() {
            return Ok(CleanupResult {
                text: String::new(),
                used_fallback: false,
                fallback_reason: None,
                latency_ms: 0,
            });
        }

        let output_lang = request
            .output_language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if request.vibe == VibePreset::Raw
            && request.language != LanguageMode::HinglishToEnglish
            && output_lang.is_none()
        {
            return Ok(CleanupResult {
                text: raw_trimmed.to_owned(),
                used_fallback: false,
                fallback_reason: None,
                latency_ms: elapsed_ms(start),
            });
        }

        if self.config.api_key.as_str().trim().is_empty() {
            return Ok(raw_fallback(raw_trimmed, "missing_api_key", start));
        }

        let primary_model = {
            let trimmed = request.model.trim();
            if trimmed.is_empty() {
                self.config.default_model.as_str()
            } else {
                trimmed
            }
        };
        let fallback_model = request
            .fallback_model
            .as_deref()
            .or(self.config.default_fallback_model.as_deref())
            .map(str::trim)
            .filter(|m| !m.is_empty() && *m != primary_model);

        let active_model = {
            let now = now_epoch_secs();
            let mut guard = self.cooldowns.lock().await;
            guard.effective_primary(primary_model, fallback_model, now)
        };

        let Some(active_model) = active_model else {
            return Ok(raw_fallback(raw_trimmed, "cooldown_active", start));
        };
        let retry_model = fallback_model.filter(|f| *f != active_model.as_str());

        let is_verbatim_translation = request.vibe == VibePreset::Raw
            && request.language != LanguageMode::HinglishToEnglish
            && output_lang.is_some();

        let bundle = if is_verbatim_translation {
            PromptBuilder::build_verbatim_translation_prompts(
                raw_trimmed,
                output_lang.unwrap_or_default(),
            )
        } else {
            let mut bundle = PromptBuilder::build_cleanup_prompts(&CleanupPromptInput {
                raw_transcript: raw_trimmed,
                vibe: request.vibe,
                language: request.language,
                output_language: output_lang,
                custom_system_prompt: request.custom_prompt.as_deref(),
                dictionary: &request.dictionary,
                target_app_name: request.target_app_name.as_deref(),
            });
            bundle.user_prompt = build_cleanup_user_message_with_context(
                raw_trimmed,
                &bundle.nonce,
                request.context_summary.as_deref(),
            );
            bundle
        };

        let timeout_ms = clamp_timeout_ms(
            if request.timeout_ms > 0 {
                request.timeout_ms
            } else {
                self.config.default_timeout_ms
            },
            DEFAULT_POST_PROCESS_TIMEOUT_MS,
        );

        let run = async {
            match self
                .attempt_cleanup(
                    &active_model,
                    &bundle,
                    raw_trimmed,
                    request,
                    is_verbatim_translation,
                )
                .await
            {
                AttemptOutcome::Cleaned(cleaned) => CleanupResult {
                    text: cleaned,
                    used_fallback: false,
                    fallback_reason: None,
                    latency_ms: elapsed_ms(start),
                },
                AttemptOutcome::PromptEchoFallback => {
                    raw_fallback(raw_trimmed, "prompt_echo_rejected", start)
                }
                AttemptOutcome::TerminalFallback(reason) => {
                    raw_fallback(raw_trimmed, reason, start)
                }
                AttemptOutcome::RetryableFallback(reason) => {
                    if let Some(retry_m) = retry_model {
                        let retry_cooling = self.is_model_in_cooldown(retry_m).await;
                        if !retry_cooling {
                            return match self
                                .attempt_cleanup(
                                    retry_m,
                                    &bundle,
                                    raw_trimmed,
                                    request,
                                    is_verbatim_translation,
                                )
                                .await
                            {
                                AttemptOutcome::Cleaned(cleaned) => CleanupResult {
                                    text: cleaned,
                                    used_fallback: false,
                                    fallback_reason: None,
                                    latency_ms: elapsed_ms(start),
                                },
                                AttemptOutcome::PromptEchoFallback => {
                                    raw_fallback(raw_trimmed, "prompt_echo_rejected", start)
                                }
                                AttemptOutcome::RetryableFallback(retry_reason) => {
                                    raw_fallback(raw_trimmed, retry_reason, start)
                                }
                                AttemptOutcome::TerminalFallback(retry_reason) => {
                                    raw_fallback(raw_trimmed, retry_reason, start)
                                }
                            };
                        }
                    }
                    raw_fallback(raw_trimmed, reason, start)
                }
            }
        };

        match tokio::time::timeout(Duration::from_millis(timeout_ms), run).await {
            Ok(result) => Ok(result),
            Err(_) => Ok(raw_fallback(raw_trimmed, "timeout", start)),
        }
    }

    async fn transform_selection(
        &self,
        request: &EditModeRequest,
    ) -> Result<CleanupResult, YapError> {
        let start = Instant::now();
        let selected_trimmed = request.selected_text.trim();
        let instruction_trimmed = request.spoken_instruction.trim();
        if selected_trimmed.is_empty() || instruction_trimmed.is_empty() {
            return Err(YapError::PostProcessRejected {
                reason: "empty_edit_input",
            });
        }
        if self.config.api_key.as_str().trim().is_empty() {
            return Err(YapError::MissingApiKey);
        }

        let primary_model = {
            let trimmed = request.model.trim();
            if trimmed.is_empty() {
                self.config.default_model.as_str()
            } else {
                trimmed
            }
        };
        let fallback_model = request
            .fallback_model
            .as_deref()
            .or(self.config.default_fallback_model.as_deref())
            .map(str::trim)
            .filter(|m| !m.is_empty() && *m != primary_model);

        let active_model = {
            let now = now_epoch_secs();
            let mut guard = self.cooldowns.lock().await;
            match guard.effective_primary(primary_model, fallback_model, now) {
                Some(model) => model,
                None => {
                    let remaining_secs = guard
                        .remaining_cooldown_secs(primary_model, now)
                        .unwrap_or(60);
                    return Err(YapError::PostProcessCooldown { remaining_secs });
                }
            }
        };
        let retry_model = fallback_model.filter(|f| *f != active_model.as_str());

        let nonce = PromptBuilder::generate_nonce();
        let (system_prompt, user_prompt) = build_edit_mode_messages(request, &nonce);
        let bundle = CleanupPromptBundle {
            system_prompt,
            user_prompt,
            nonce,
        };
        // Whitelist 12-word windows originating from the user's selected text or spoken command
        // while still rejecting any prompt/instruction echo from the system or wrapper framing.
        let echo_baseline = format!("{selected_trimmed} {instruction_trimmed}");

        let timeout_ms = clamp_timeout_ms(
            if request.timeout_ms > 0 {
                request.timeout_ms
            } else {
                self.config.default_timeout_ms
            },
            DEFAULT_POST_PROCESS_TIMEOUT_MS,
        );

        let run = async {
            let primary_outcome = self
                .attempt_edit(&active_model, &bundle, &echo_baseline)
                .await;
            match primary_outcome {
                AttemptOutcome::RetryableFallback(_) => {
                    if let Some(retry_m) = retry_model {
                        let retry_cooling = self.is_model_in_cooldown(retry_m).await;
                        if !retry_cooling {
                            let retry_outcome =
                                self.attempt_edit(retry_m, &bundle, &echo_baseline).await;
                            return self.edit_outcome_to_result(retry_outcome, timeout_ms, start);
                        }
                    }
                    self.edit_outcome_to_result(primary_outcome, timeout_ms, start)
                }
                other => self.edit_outcome_to_result(other, timeout_ms, start),
            }
        };

        match tokio::time::timeout(Duration::from_millis(timeout_ms), run).await {
            Ok(result) => result,
            Err(_) => Err(YapError::Timeout {
                operation: "Edit mode transform",
                timeout_ms,
            }),
        }
    }
}

fn raw_fallback(raw: &str, reason: impl Into<String>, start: Instant) -> CleanupResult {
    CleanupResult {
        text: raw.to_owned(),
        used_fallback: true,
        fallback_reason: Some(reason.into()),
        latency_ms: elapsed_ms(start),
    }
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn now_epoch_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn clamp_timeout_ms(timeout_ms: u64, default_ms: u64) -> u64 {
    if timeout_ms == 0 {
        default_ms
    } else {
        timeout_ms.min(MAX_TIMEOUT_MS)
    }
}
