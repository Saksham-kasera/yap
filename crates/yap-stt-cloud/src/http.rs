//! Shared HTTP client configuration, URL host extraction, and friendly HTTP error messages.
//!
//! Privacy invariant: Never log API keys, audio bytes, transcripts, prompts, or response bodies.

use std::collections::HashMap;
use std::time::Duration;

use reqwest::header::HeaderMap;
use reqwest::Client;
use yap_core::identity::APP_NAME;
use yap_core::prompts::LLMCooldownManager;
use yap_core::traits::YapError;

/// Rate-limit header allowlist read from HTTP 429 responses.
const RATE_LIMIT_HEADERS: [&str; 4] = [
    "retry-after",
    "x-ratelimit-remaining-requests",
    "x-ratelimit-reset-requests",
    "x-ratelimit-reset-tokens",
];

/// Builds a shared `reqwest::Client` configured with Windows `native-tls` (SChannel)
/// and HTTP/2 + connection pooling reuse.
///
/// Zero telemetry headers or analytics hooks are added.
pub fn build_http_client() -> Result<Client, YapError> {
    Client::builder()
        .pool_idle_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(2)
        .http2_adaptive_window(true)
        .user_agent(format!("{APP_NAME}/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|err| YapError::NetworkError(classify_reqwest_error(&err)))
}

/// Extracts the host (without port) from a normalized `http://` or `https://` URL.
#[must_use]
pub fn extract_host(url: &str) -> Option<&str> {
    let (_, rest) = url.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let end = after_open.find(']')?;
        let bracketed = &authority[..=end + 1];
        return if bracketed.len() > 2 {
            Some(bracketed)
        } else {
            None
        };
    }
    let host = match authority.rsplit_once(':') {
        Some((h, _)) => h,
        None => authority,
    };
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// Maps a non-200 HTTP status code into a concise, actionable, privacy-safe user message.
///
/// Ported from `reference/Sources/TranscriptionService.swift::friendlyHTTPMessage`.
#[must_use]
pub fn friendly_http_message(status: u16, host: Option<&str>) -> String {
    let provider = host
        .filter(|h| !h.trim().is_empty())
        .unwrap_or("the provider");
    match status {
        401 => format!("Invalid API key for {provider}. Open Settings to fix it."),
        403 => format!(
            "Key lacks permission for this endpoint at {provider} (HTTP 403). Check the key's scopes."
        ),
        404 => format!(
            "Endpoint not found at {provider} (HTTP 404). Base URL is likely wrong for this provider."
        ),
        413 => format!(
            "Audio file too large for {provider} (HTTP 413). Try a shorter recording."
        ),
        400 => "Provider rejected the request (HTTP 400). Check your model name and Base URL in Settings."
            .to_owned(),
        429 => format!(
            "Rate limit reached at {provider} (HTTP 429). Wait a moment and try again."
        ),
        500..=599 => {
            format!("Provider error at {provider} (HTTP {status}). Try again in a moment.")
        }
        _ => format!("Request failed at {provider} (HTTP {status})."),
    }
}

/// Extracts only allowlisted rate-limit headers from a `reqwest` response.
pub(crate) fn extract_rate_limit_headers(headers: &HeaderMap) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for name in RATE_LIMIT_HEADERS {
        if let Some(val) = headers.get(name).and_then(|v| v.to_str().ok()) {
            map.insert(name.to_owned(), val.to_owned());
        }
    }
    map
}

/// Parses an optional `Retry-After` duration in whole seconds (ceiling, clamped).
pub(crate) fn parse_retry_after_secs(headers: &HeaderMap) -> Option<u64> {
    let raw = headers.get("retry-after")?.to_str().ok()?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(secs);
    }
    LLMCooldownManager::parse_groq_duration(raw)
        .filter(|secs| secs.is_finite() && *secs >= 0.0)
        .map(|secs| secs.ceil() as u64)
}

/// Classifies a `reqwest::Error` into a privacy-safe category string without leaking URLs or bodies.
pub(crate) fn classify_reqwest_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "request_timeout".to_owned()
    } else if err.is_connect() {
        "connection_failed".to_owned()
    } else if err.is_body() {
        "body_transfer_failed".to_owned()
    } else if err.is_decode() {
        "response_decode_failed".to_owned()
    } else if err.is_builder() {
        "client_configuration_error".to_owned()
    } else if err.is_redirect() {
        "redirect_error".to_owned()
    } else {
        "transport_error".to_owned()
    }
}
