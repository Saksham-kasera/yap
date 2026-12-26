//! Dictation pipeline state machine, generation-scoped `RecordingCaptureTiming`,
//! `WaveformAmplitude` math, and `TranscriptionErrorPresentation`.
//!
//! Ported from `reference/Sources/AppState.swift`, `RecordingCaptureTiming.swift`,
//! `WaveformAmplitude.swift`, and `TranscriptionErrorPresentationCore.swift`.

use crate::config::EngineMode;
use crate::traits::YapError;

/// Returns `true` when a failed cloud transcription should automatically fall back
/// to the installed local offline STT model.
#[must_use]
pub fn should_fallback_to_local(
    engine: EngineMode,
    cloud_err: &YapError,
    has_installed_local_model: bool,
) -> bool {
    if !has_installed_local_model || engine != EngineMode::AutoFallback {
        return false;
    }
    matches!(
        cloud_err,
        YapError::NetworkError(_)
            | YapError::Timeout { .. }
            | YapError::RateLimited { .. }
            | YapError::MissingApiKey
            | YapError::HttpStatus {
                status: 500..=599,
                ..
            }
    )
}

/// Top-level dictation pipeline state machine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DictationState {
    #[default]
    Idle,
    PendingStart,
    Starting,
    Recording,
    Transcribing,
    PostProcessing,
    Inserting,
    Error(String),
}

impl DictationState {
    #[must_use]
    pub const fn is_active(&self) -> bool {
        matches!(
            self,
            Self::PendingStart
                | Self::Starting
                | Self::Recording
                | Self::Transcribing
                | Self::PostProcessing
                | Self::Inserting
        )
    }

    #[must_use]
    pub const fn is_busy_transcribing(&self) -> bool {
        matches!(
            self,
            Self::Transcribing | Self::PostProcessing | Self::Inserting
        )
    }

    #[must_use]
    pub fn can_transition_to(&self, next: &Self) -> bool {
        if matches!(next, Self::Error(_)) {
            return true;
        }
        matches!(
            (self, next),
            (Self::Idle, Self::PendingStart | Self::Starting | Self::Idle)
                | (
                    Self::PendingStart,
                    Self::Starting | Self::Recording | Self::Idle
                )
                | (Self::Starting, Self::Recording | Self::Idle)
                | (Self::Recording, Self::Transcribing | Self::Idle)
                | (
                    Self::Transcribing,
                    Self::PostProcessing | Self::Inserting | Self::Idle
                )
                | (Self::PostProcessing, Self::Inserting | Self::Idle)
                | (Self::Inserting, Self::Idle)
                | (
                    Self::Error(_),
                    Self::Idle | Self::PendingStart | Self::Starting
                )
        )
    }
}

/// Generation-scoped readiness event emitted on the first non-silent audio frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureReadyEvent {
    pub generation: u64,
    pub started_at_ms: u64,
}

/// Keeps capture duration independent of when the first non-silent audio frame arrives
/// and guards against stale async startup / cancellation races.
#[derive(Debug, Default, Clone)]
pub struct RecordingCaptureTiming {
    generation: u64,
    started_at_ms: Option<u64>,
    reported_ready: bool,
}

impl RecordingCaptureTiming {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserves a fresh session generation before background capture startup begins.
    pub fn prepare(&mut self) -> u64 {
        self.invalidate();
        self.generation
    }

    /// Attaches capture start time only if this startup generation has not been superseded.
    pub fn start(&mut self, started_at_ms: u64, generation: u64) {
        if self.generation != generation || self.started_at_ms.is_some() {
            return;
        }
        self.started_at_ms = Some(started_at_ms);
    }

    /// Invalidates any queued readiness callbacks before asynchronous shutdown begins.
    pub fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.started_at_ms = None;
        self.reported_ready = false;
    }

    /// Reports readiness once per recording on the first non-silent audio frame.
    pub fn recording_start_if_ready(&mut self, rms: f32) -> Option<CaptureReadyEvent> {
        if self.reported_ready || !rms.is_finite() || rms <= 0.0 {
            return None;
        }
        let started_at_ms = self.started_at_ms?;
        self.reported_ready = true;
        Some(CaptureReadyEvent {
            generation: self.generation,
            started_at_ms,
        })
    }

    #[must_use]
    pub const fn is_current_generation(&self, generation: u64) -> bool {
        self.generation == generation
    }

    #[must_use]
    pub const fn is_current_event(&self, event: CaptureReadyEvent) -> bool {
        self.started_at_ms.is_some() && self.is_current_generation(event.generation)
    }
}

/// Pure bar-height math for the native recording waveform overlay.
pub struct WaveformAmplitude;

impl WaveformAmplitude {
    pub const FULL_PULSE_LEVEL: f64 = 0.1;

    /// Returns a normalized bar amplitude in `0.0..=1.0`.
    #[must_use]
    pub fn bar_amplitude(
        raw_level: f32,
        multiplier: f64,
        index: usize,
        pulse_time: Option<f64>,
    ) -> f64 {
        let level = if raw_level.is_finite() {
            f64::from(raw_level.max(0.0))
        } else {
            0.0
        };
        let base = (level * multiplier).min(1.0);

        let Some(t) = pulse_time else {
            return base;
        };

        let traveling_wave = 0.5 + 0.5 * ((t * 6.2) - (index as f64) * 0.78).sin();
        let shimmer = 0.5 + 0.5 * ((t * 3.1) + (index as f64) * 0.5).sin();
        let pulse = traveling_wave * 0.22 + shimmer * 0.06;

        let saturation_relief = base * (0.74 + pulse);
        let activity = (level / Self::FULL_PULSE_LEVEL).min(1.0);
        let quiet_pulse = (1.0 - base) * (0.04 + pulse * 0.28) * activity;
        (saturation_relief + quiet_pulse).min(1.0)
    }
}

/// Friendly, actionable user-facing messages for transcription and HTTP errors.
pub struct TranscriptionErrorPresentation;

impl TranscriptionErrorPresentation {
    #[must_use]
    pub fn message_for_http_status(status: u16, provider_name: &str) -> String {
        match status {
            400 => format!(
                "{provider_name} rejected the request (HTTP 400) — check your model ID and settings."
            ),
            401 => format!(
                "Invalid {provider_name} API key (HTTP 401) — update your key in Settings."
            ),
            403 => format!(
                "Access forbidden by {provider_name} (HTTP 403) — check your API key permissions."
            ),
            404 => format!(
                "Endpoint or model not found on {provider_name} (HTTP 404) — check your base URL and model ID."
            ),
            413 => format!(
                "Audio clip is too large for {provider_name} (HTTP 413) — try a shorter dictation."
            ),
            429 => format!(
                "{provider_name} rate limit reached (HTTP 429) — please wait a moment and try again."
            ),
            500..=599 => format!(
                "{provider_name} server error (HTTP {status}) — please try again shortly."
            ),
            other => format!("{provider_name} returned HTTP {other}."),
        }
    }

    #[must_use]
    pub fn message_for_error(error: &YapError, is_online: bool) -> String {
        match error {
            YapError::Timeout { .. } => {
                if is_online {
                    "Request timed out — try again".to_owned()
                } else {
                    "No internet — check connection".to_owned()
                }
            }
            YapError::NetworkError(details) => {
                let lower = details.to_ascii_lowercase();
                if lower.contains("connection lost") || lower.contains("reset") {
                    "Connection lost — retry or try another network".to_owned()
                } else if !is_online
                    || lower.contains("dns")
                    || lower.contains("offline")
                    || lower.contains("not connected")
                    || lower.contains("cannot find host")
                    || lower.contains("network")
                {
                    "No internet — check connection".to_owned()
                } else if lower.contains("timed out") || lower.contains("timeout") {
                    "Request timed out — try again".to_owned()
                } else {
                    format!("Network error: {details}")
                }
            }
            YapError::HttpStatus { status, .. } => Self::message_for_http_status(*status, "API"),
            YapError::MissingApiKey => "No API key configured — add one to start dictating.".into(),
            YapError::InvalidApiKey => "Invalid API key — check your key in Settings.".into(),
            YapError::MicrophoneNotFound => {
                "No microphone detected — plug in or select a microphone.".into()
            }
            YapError::MicrophonePermissionDenied => {
                "Microphone access denied — allow Yap in Windows Privacy Settings.".into()
            }
            YapError::MicrophoneDisconnected => "Microphone disconnected during recording.".into(),
            other => other.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_to_local_respects_engine_mode_error_and_installed_model() {
        assert!(!should_fallback_to_local(
            EngineMode::Cloud,
            &YapError::NetworkError("offline".into()),
            true,
        ));
        assert!(!should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::NetworkError("offline".into()),
            false,
        ));
        assert!(should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::NetworkError("offline".into()),
            true,
        ));
        assert!(should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::Timeout {
                operation: "stt",
                timeout_ms: 20_000,
            },
            true,
        ));
        assert!(should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::RateLimited {
                retry_after_secs: Some(5),
                message: "429".into(),
            },
            true,
        ));
        assert!(should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::MissingApiKey,
            true,
        ));
        assert!(should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::HttpStatus {
                status: 503,
                message: "unavailable".into(),
            },
            true,
        ));
        assert!(!should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::Cancelled,
            true,
        ));
        assert!(!should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::EmptyAudio,
            true,
        ));
        assert!(!should_fallback_to_local(
            EngineMode::AutoFallback,
            &YapError::HttpStatus {
                status: 400,
                message: "bad request".into(),
            },
            true,
        ));
    }

    #[test]
    fn dictation_state_transitions() {
        assert!(DictationState::Idle.can_transition_to(&DictationState::PendingStart));
        assert!(DictationState::Idle.can_transition_to(&DictationState::Starting));
        assert!(DictationState::Starting.can_transition_to(&DictationState::Recording));
        assert!(DictationState::Recording.can_transition_to(&DictationState::Transcribing));
        assert!(DictationState::Transcribing.can_transition_to(&DictationState::PostProcessing));
        assert!(DictationState::Transcribing.can_transition_to(&DictationState::Inserting));
        assert!(DictationState::PostProcessing.can_transition_to(&DictationState::Inserting));
        assert!(DictationState::Inserting.can_transition_to(&DictationState::Idle));
        assert!(DictationState::Recording.can_transition_to(&DictationState::Idle));
        assert!(DictationState::Transcribing.can_transition_to(&DictationState::Idle));
        assert!(!DictationState::Idle.can_transition_to(&DictationState::Inserting));
        assert!(!DictationState::Idle.can_transition_to(&DictationState::PostProcessing));
    }

    #[test]
    fn recording_capture_timing_generations_and_races() {
        let mut timing = RecordingCaptureTiming::new();
        assert_eq!(timing.recording_start_if_ready(0.1), None);

        let g1 = timing.prepare();
        timing.start(1000, g1);
        assert_eq!(timing.recording_start_if_ready(0.0), None);
        let ev1 = timing.recording_start_if_ready(0.1).expect("ready");
        assert_eq!(ev1.started_at_ms, 1000);
        assert!(timing.is_current_event(ev1));
        assert_eq!(timing.recording_start_if_ready(0.2), None);

        timing.invalidate();
        assert!(!timing.is_current_event(ev1));
        assert_eq!(timing.recording_start_if_ready(0.5), None);

        let pending = timing.prepare();
        assert!(timing.is_current_generation(pending));
        timing.invalidate();
        timing.start(2000, pending);
        assert!(!timing.is_current_generation(pending));
        assert_eq!(timing.recording_start_if_ready(0.5), None);

        let first = timing.prepare();
        timing.invalidate();
        let second = timing.prepare();
        timing.start(3000, first);
        assert_eq!(timing.recording_start_if_ready(0.5), None);
        timing.start(5000, second);
        timing.start(3000, first);
        let ev2 = timing.recording_start_if_ready(0.5).expect("second ready");
        assert_eq!(ev2.started_at_ms, 5000);

        let g_dup = timing.prepare();
        timing.start(7000, g_dup);
        timing.start(12000, g_dup);
        assert_eq!(
            timing.recording_start_if_ready(0.5).unwrap().started_at_ms,
            7000
        );
        timing.start(17000, g_dup);
        assert_eq!(timing.recording_start_if_ready(0.5), None);
    }

    #[test]
    fn waveform_amplitude_invariants() {
        let full = [0.35, 0.55, 0.75, 0.9, 1.0, 0.9, 0.75, 0.55, 0.35];
        let compact = [0.5, 0.75, 1.0, 0.75, 0.5];

        for multipliers in [full.as_slice(), compact.as_slice()] {
            for (index, &mult) in multipliers.iter().enumerate() {
                for step in 0..=240 {
                    let time = f64::from(step) / 60.0;
                    let silent = WaveformAmplitude::bar_amplitude(0.0, mult, index, Some(time));
                    assert!(silent <= 0.001, "silence must stay flat, got {silent}");

                    let invalid = WaveformAmplitude::bar_amplitude(
                        f32::NEG_INFINITY,
                        mult,
                        index,
                        Some(time),
                    );
                    assert!(invalid <= 0.001, "invalid levels must render as silence");

                    let quiet = WaveformAmplitude::bar_amplitude(0.12, mult, index, Some(time));
                    assert!(quiet >= 0.06, "quiet speech must stay visible, got {quiet}");

                    let speech = WaveformAmplitude::bar_amplitude(0.6, mult, index, Some(time));
                    assert!(speech > quiet, "louder input must draw taller bars");
                    assert!(speech <= 1.0, "amplitude must stay clamped <= 1.0");
                }
            }
        }

        assert!((WaveformAmplitude::bar_amplitude(0.5, 0.5, 0, None) - 0.25).abs() < 1e-6);
        assert!(WaveformAmplitude::bar_amplitude(3.0, 1.0, 0, Some(1.5)) <= 1.0);
    }

    #[test]
    fn transcription_error_presentation_messages() {
        assert!(
            TranscriptionErrorPresentation::message_for_http_status(401, "Groq")
                .to_lowercase()
                .contains("api key")
        );
        assert!(
            TranscriptionErrorPresentation::message_for_http_status(413, "Groq")
                .to_lowercase()
                .contains("large")
        );
        assert!(
            TranscriptionErrorPresentation::message_for_http_status(429, "Groq")
                .to_lowercase()
                .contains("rate")
        );
        assert!(
            TranscriptionErrorPresentation::message_for_http_status(503, "Groq")
                .to_lowercase()
                .contains("server")
        );

        let timeout = YapError::Timeout {
            operation: "transcription",
            timeout_ms: 20_000,
        };
        assert_eq!(
            TranscriptionErrorPresentation::message_for_error(&timeout, true),
            "Request timed out — try again"
        );
        assert_eq!(
            TranscriptionErrorPresentation::message_for_error(&timeout, false),
            "No internet — check connection"
        );
        assert_eq!(
            TranscriptionErrorPresentation::message_for_error(
                &YapError::NetworkError("dns lookup failed".into()),
                false
            ),
            "No internet — check connection"
        );
    }
}
