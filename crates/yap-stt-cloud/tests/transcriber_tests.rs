//! Deterministic offline integration tests for `GroqTranscriber`, WAV encoding,
//! HTTP error mapping, URL transport security, and `GET /models` validation.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{watch, Mutex};
use yap_core::config::LanguageMode;
use yap_core::traits::{AudioBuffer, Transcriber, TranscriberKind, TranscriptionRequest, YapError};
use yap_stt_cloud::{
    encode_pcm16_wav_in_ram, friendly_http_message, validate_api_key_with_timeout, GroqTranscriber,
    GroqTranscriberConfig,
};

#[derive(Debug, Clone)]
struct CapturedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct MockResponse {
    status: u16,
    reason: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    delay: Duration,
}

impl MockResponse {
    fn json(status: u16, body: impl Into<String>) -> Self {
        let reason = match status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            413 => "Payload Too Large",
            429 => "Too Many Requests",
            500 => "Internal Server Error",
            503 => "Service Unavailable",
            _ => "Error",
        };
        Self {
            status,
            reason,
            headers: vec![("Content-Type", "application/json".to_owned())],
            body: body.into().into_bytes(),
            delay: Duration::ZERO,
        }
    }

    fn with_header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

async fn spawn_mock_server<F>(handler: F) -> (String, Arc<Mutex<Vec<CapturedRequest>>>)
where
    F: Fn(&CapturedRequest) -> MockResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_bg = Arc::clone(&captured);
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let captured_conn = Arc::clone(&captured_bg);
            let handler_conn = Arc::clone(&handler);
            tokio::spawn(async move {
                let Some(req) = read_http_request(&mut socket).await else {
                    return;
                };
                let resp = handler_conn(&req);
                captured_conn.lock().await.push(req);
                if !resp.delay.is_zero() {
                    tokio::time::sleep(resp.delay).await;
                }
                let mut raw = format!(
                    "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    resp.status,
                    resp.reason,
                    resp.body.len()
                );
                for (k, v) in &resp.headers {
                    raw.push_str(&format!("{k}: {v}\r\n"));
                }
                raw.push_str("\r\n");
                let _ = socket.write_all(raw.as_bytes()).await;
                let _ = socket.write_all(&resp.body).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (
        format!("http://127.0.0.1:{}/openai/v1", addr.port()),
        captured,
    )
}

async fn read_http_request(socket: &mut tokio::net::TcpStream) -> Option<CapturedRequest> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = socket.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            break pos;
        }
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    let body_start = header_end + 4;
    let content_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);

    let mut body = buf[body_start..].to_vec();
    while body.len() < content_length {
        let n = socket.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Some(CapturedRequest {
        method,
        path,
        headers,
        body,
    })
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn sample_audio() -> AudioBuffer {
    AudioBuffer::new_16k_mono(vec![0, 1200, -1200, 3400, -3400, 0, 500, -500])
}

fn sample_request(model: &str) -> TranscriptionRequest {
    TranscriptionRequest {
        model: model.to_owned(),
        language: LanguageMode::English,
        language_hint: Some("en".to_owned()),
        prompt_hint: None,
        timeout_ms: 5_000,
    }
}

#[test]
fn wav_in_ram_encodes_valid_16khz_mono_pcm16_header_and_samples() {
    let audio = sample_audio();
    let wav = encode_pcm16_wav_in_ram(&audio).expect("WAV encoding should succeed");
    let bytes = wav.as_slice();

    // 44-byte WAV header + 8 samples * 2 bytes = 60 bytes
    assert_eq!(bytes.len(), 44 + audio.samples_16k_mono.len() * 2);
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    assert_eq!(&bytes[12..16], b"fmt ");
    assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), 1); // PCM
    assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 1); // mono
    assert_eq!(
        u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
        16_000
    );
    assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16); // bits per sample
    assert_eq!(&bytes[36..40], b"data");
    assert_eq!(
        u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as usize,
        audio.samples_16k_mono.len() * 2
    );
    // Verify first non-zero sample round-trip
    assert_eq!(i16::from_le_bytes([bytes[46], bytes[47]]), 1200);
}

#[test]
fn wav_in_ram_rejects_empty_audio() {
    let empty = AudioBuffer::new_16k_mono(Vec::new());
    assert_eq!(encode_pcm16_wav_in_ram(&empty), Err(YapError::EmptyAudio));
}

#[test]
fn response_format_selects_verbose_json_only_for_whisper_models() {
    assert_eq!(
        GroqTranscriber::response_format_for_model("whisper-1"),
        "verbose_json"
    );
    assert_eq!(
        GroqTranscriber::response_format_for_model("whisper-large-v3"),
        "verbose_json"
    );
    assert_eq!(
        GroqTranscriber::response_format_for_model("  WHISPER-LARGE-V3-TURBO  "),
        "verbose_json"
    );
    assert_eq!(
        GroqTranscriber::response_format_for_model("gpt-4o-transcribe"),
        "json"
    );
}

#[test]
fn friendly_http_messages_cover_all_documented_status_codes() {
    assert!(friendly_http_message(400, Some("api.groq.com")).contains("HTTP 400"));
    assert!(friendly_http_message(401, Some("api.groq.com")).contains("Invalid API key"));
    assert!(friendly_http_message(401, Some("api.groq.com")).contains("api.groq.com"));
    assert!(friendly_http_message(403, Some("api.groq.com")).contains("HTTP 403"));
    assert!(friendly_http_message(404, Some("api.groq.com")).contains("HTTP 404"));
    assert!(friendly_http_message(413, Some("api.groq.com")).contains("HTTP 413"));
    assert!(friendly_http_message(429, Some("api.groq.com")).contains("HTTP 429"));
    assert!(friendly_http_message(503, Some("api.groq.com")).contains("HTTP 503"));
    assert!(friendly_http_message(418, None).contains("the provider"));
}

#[test]
fn non_https_remote_base_url_is_rejected_while_loopback_http_is_allowed() {
    let remote_http =
        GroqTranscriberConfig::new("gsk_test_key").with_base_url("http://api.groq.com/openai/v1");
    let err = GroqTranscriber::new(remote_http).expect_err("non-HTTPS remote URL must fail");
    assert!(matches!(err, YapError::InvalidBaseUrl(_)));

    let remote_https =
        GroqTranscriberConfig::new("gsk_test_key").with_base_url("https://api.groq.com/openai/v1/");
    let transcriber = GroqTranscriber::new(remote_https).expect("HTTPS remote URL should succeed");
    assert_eq!(transcriber.base_url(), "https://api.groq.com/openai/v1");
    assert_eq!(transcriber.kind(), TranscriberKind::Cloud);

    let local_http =
        GroqTranscriberConfig::new("gsk_test_key").with_base_url("http://127.0.0.1:8080/v1");
    assert!(GroqTranscriber::new(local_http).is_ok());

    let localhost_http =
        GroqTranscriberConfig::new("gsk_test_key").with_base_url("http://localhost:8080/v1");
    assert!(GroqTranscriber::new(localhost_http).is_ok());
}

#[tokio::test]
async fn transcriber_multipart_upload_sends_wav_and_parses_verbose_json() {
    let (base_url, captured) = spawn_mock_server(|_req| {
        MockResponse::json(
            200,
            r#"{"text":"Hello from Yap.","language":"english","segments":[{"no_speech_prob":0.02,"text":"Hello from Yap."}]}"#,
        )
    })
    .await;

    let transcriber = GroqTranscriber::new(
        GroqTranscriberConfig::new("gsk_secret_test_key").with_base_url(base_url),
    )
    .unwrap();

    let result = transcriber
        .transcribe(&sample_audio(), &sample_request("whisper-large-v3-turbo"))
        .await
        .expect("transcription should succeed");

    assert_eq!(result.text, "Hello from Yap.");
    assert_eq!(result.detected_language.as_deref(), Some("english"));
    assert!(!result.filtered_as_hallucination);

    let requests = captured.lock().await;
    assert_eq!(requests.len(), 1);
    let req = &requests[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/openai/v1/audio/transcriptions");
    assert_eq!(
        req.headers.get("authorization").map(String::as_str),
        Some("Bearer gsk_secret_test_key")
    );
    let content_type = req.headers.get("content-type").unwrap();
    assert!(content_type.starts_with("multipart/form-data; boundary="));

    let body_str = String::from_utf8_lossy(&req.body);
    assert!(body_str.contains("name=\"model\""));
    assert!(body_str.contains("whisper-large-v3-turbo"));
    assert!(body_str.contains("name=\"response_format\""));
    assert!(body_str.contains("verbose_json"));
    assert!(body_str.contains("name=\"language\""));
    assert!(body_str.contains("\r\n\r\nen\r\n"));
    assert!(body_str.contains("name=\"file\"; filename=\"audio.wav\""));
    assert!(find_subsequence(&req.body, b"RIFF").is_some());
    assert!(find_subsequence(&req.body, b"WAVE").is_some());
}

#[tokio::test]
async fn transcriber_uses_json_format_for_non_whisper_models() {
    let (base_url, captured) =
        spawn_mock_server(|_req| MockResponse::json(200, r#"{"text":"Plain json transcript."}"#))
            .await;

    let transcriber =
        GroqTranscriber::new(GroqTranscriberConfig::new("gsk_test").with_base_url(base_url))
            .unwrap();

    let mut req = sample_request("gpt-4o-transcribe");
    req.language = LanguageMode::Auto;
    req.language_hint = None;

    let result = transcriber.transcribe(&sample_audio(), &req).await.unwrap();
    assert_eq!(result.text, "Plain json transcript.");

    let requests = captured.lock().await;
    let body_str = String::from_utf8_lossy(&requests[0].body);
    assert!(body_str.contains("name=\"response_format\""));
    assert!(!body_str.contains("verbose_json"));
    assert!(body_str.contains("\r\n\r\njson\r\n"));
    assert!(!body_str.contains("name=\"language\""));
}

#[tokio::test]
async fn validate_api_key_handles_200_and_401_and_rejects_remote_http() {
    let (ok_url, ok_captured) =
        spawn_mock_server(|_req| MockResponse::json(200, r#"{"data":[]}"#)).await;
    validate_api_key_with_timeout("gsk_good_key", &ok_url, 5_000)
        .await
        .expect("HTTP 200 should validate");

    {
        let reqs = ok_captured.lock().await;
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].method, "GET");
        assert_eq!(reqs[0].path, "/openai/v1/models");
        assert_eq!(
            reqs[0].headers.get("authorization").map(String::as_str),
            Some("Bearer gsk_good_key")
        );
    }

    let (unauth_url, _) =
        spawn_mock_server(|_req| MockResponse::json(401, r#"{"error":"unauthorized"}"#)).await;
    let err = validate_api_key_with_timeout("gsk_bad_key", &unauth_url, 5_000)
        .await
        .expect_err("HTTP 401 should fail validation");
    assert_eq!(err, YapError::InvalidApiKey);

    let remote_err = validate_api_key_with_timeout("gsk_key", "http://example.com/v1", 5_000)
        .await
        .expect_err("non-HTTPS remote URL must be rejected");
    assert!(matches!(remote_err, YapError::InvalidBaseUrl(_)));
}

#[tokio::test]
async fn transcriber_maps_http_errors_and_timeouts_and_cancellation() {
    let (err_url, _) = spawn_mock_server(|_req| {
        MockResponse::json(429, r#"{"error":"rate limit"}"#).with_header("Retry-After", "12")
    })
    .await;
    let transcriber =
        GroqTranscriber::new(GroqTranscriberConfig::new("gsk_test").with_base_url(err_url))
            .unwrap();
    let err = transcriber
        .transcribe(&sample_audio(), &sample_request("whisper-large-v3"))
        .await
        .unwrap_err();
    match err {
        YapError::RateLimited {
            retry_after_secs,
            message,
        } => {
            assert_eq!(retry_after_secs, Some(12));
            assert!(message.contains("429"));
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }

    let (slow_url, _) = spawn_mock_server(|_req| {
        MockResponse::json(200, r#"{"text":"late"}"#).with_delay(Duration::from_millis(400))
    })
    .await;
    let slow_transcriber = GroqTranscriber::new(
        GroqTranscriberConfig::new("gsk_test")
            .with_base_url(slow_url.clone())
            .with_timeout_ms(80),
    )
    .unwrap();
    let mut fast_req = sample_request("whisper-large-v3");
    fast_req.timeout_ms = 80;
    let timeout_err = slow_transcriber
        .transcribe(&sample_audio(), &fast_req)
        .await
        .unwrap_err();
    assert!(matches!(timeout_err, YapError::Timeout { .. }));

    // Cancellation support
    let cancel_transcriber = GroqTranscriber::new(
        GroqTranscriberConfig::new("gsk_test")
            .with_base_url(slow_url)
            .with_timeout_ms(5_000),
    )
    .unwrap();
    let (tx, mut rx) = watch::channel(false);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        let _ = tx.send(true);
    });
    let cancel_err = cancel_transcriber
        .transcribe_with_cancel(
            &sample_audio(),
            &sample_request("whisper-large-v3"),
            &mut rx,
        )
        .await
        .unwrap_err();
    assert_eq!(cancel_err, YapError::Cancelled);
}

#[tokio::test]
async fn transcriber_filters_silent_whisper_hallucinations_via_verbose_json() {
    let (base_url, _) = spawn_mock_server(|_req| {
        MockResponse::json(
            200,
            r#"{"text":"Thank you for watching!","language":"english","segments":[{"no_speech_prob":0.92,"text":"Thank you for watching!"}]}"#,
        )
    })
    .await;

    let transcriber =
        GroqTranscriber::new(GroqTranscriberConfig::new("gsk_test").with_base_url(base_url))
            .unwrap();

    let result = transcriber
        .transcribe(&sample_audio(), &sample_request("whisper-large-v3-turbo"))
        .await
        .expect("hallucination response should parse cleanly");

    assert_eq!(result.text, "");
    assert!(result.filtered_as_hallucination);
}

#[tokio::test]
async fn transcriber_maps_400_401_403_404_413_and_503_to_friendly_errors() {
    for (status, expected_substr) in [
        (400u16, "HTTP 400"),
        (401, "Invalid API key"),
        (403, "HTTP 403"),
        (404, "HTTP 404"),
        (413, "HTTP 413"),
        (503, "HTTP 503"),
    ] {
        let (base_url, _) =
            spawn_mock_server(move |_req| MockResponse::json(status, r#"{"error":"secret_raw"}"#))
                .await;
        let transcriber =
            GroqTranscriber::new(GroqTranscriberConfig::new("gsk_test").with_base_url(base_url))
                .unwrap();
        let err = transcriber
            .transcribe(&sample_audio(), &sample_request("whisper-large-v3-turbo"))
            .await
            .unwrap_err();
        match err {
            YapError::HttpStatus {
                status: got,
                message,
            } => {
                assert_eq!(got, status);
                assert!(
                    message.contains(expected_substr),
                    "expected '{expected_substr}' in '{message}'"
                );
                assert!(!message.contains("secret_raw"));
            }
            other => panic!("expected HttpStatus({status}), got {other:?}"),
        }
    }
}

#[test]
fn transcriber_debug_redacts_api_key() {
    let secret = "gsk_super_secret_transcriber_key_999";
    let cfg = GroqTranscriberConfig::new(secret);
    assert!(!format!("{cfg:?}").contains(secret));
    let transcriber = GroqTranscriber::new(cfg).unwrap();
    assert!(!format!("{transcriber:?}").contains(secret));
}

#[tokio::test]
async fn transcriber_forwards_stt_prompt_and_uses_verbose_json_for_whisper_large_v3() {
    let (base_url, captured) = spawn_mock_server(|_req| {
        MockResponse::json(
            200,
            r#"{"text":"Kaser shipped HushFlow today.","language":"en","segments":[{"no_speech_prob":0.01,"text":"Kaser shipped HushFlow today."}]}"#,
        )
    })
    .await;

    let transcriber =
        GroqTranscriber::new(GroqTranscriberConfig::new("gsk_test").with_base_url(base_url))
            .unwrap();

    let dictionary = vec![
        yap_core::config::DictionaryEntry {
            term: "Kaser".to_owned(),
            phonetic_hint: Some("Kaiser".to_owned()),
        },
        yap_core::config::DictionaryEntry {
            term: "HushFlow".to_owned(),
            phonetic_hint: None,
        },
    ];
    let stt_prompt =
        yap_core::prompts::build_stt_prompt(LanguageMode::HinglishToEnglish, &dictionary)
            .expect("STT prompt should be generated");

    let req = TranscriptionRequest {
        model: "whisper-large-v3".to_owned(),
        language: LanguageMode::HinglishToEnglish,
        language_hint: None,
        prompt_hint: Some(format!("  {stt_prompt}  ")),
        timeout_ms: 5_000,
    };

    let result = transcriber.transcribe(&sample_audio(), &req).await.unwrap();
    assert_eq!(result.text, "Kaser shipped HushFlow today.");
    assert!(!result.filtered_as_hallucination);

    let reqs = captured.lock().await;
    assert_eq!(reqs.len(), 1);
    let body_str = String::from_utf8_lossy(&reqs[0].body);
    assert!(body_str.contains("name=\"model\"\r\n\r\nwhisper-large-v3\r\n"));
    assert!(body_str.contains("name=\"response_format\"\r\n\r\nverbose_json\r\n"));
    assert!(body_str.contains(&format!("name=\"prompt\"\r\n\r\n{stt_prompt}\r\n")));
    assert!(!body_str.contains("name=\"language\""));
}
