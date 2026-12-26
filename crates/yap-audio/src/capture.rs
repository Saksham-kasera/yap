//! WASAPI shared-mode audio capture via `cpal`, latency/readiness tracking, and typed errors.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind as CpalErrorKind, FromSample, Sample, SampleFormat, Stream, StreamConfig};
use yap_core::traits::{AudioBuffer, YapError, TARGET_SAMPLE_RATE_HZ};
use zeroize::Zeroize;

use crate::resample::{f32_to_i16, resample_to_16k_mono_i16};
use crate::rms::{calculate_rms_f32, downmix_to_mono_f32};

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Metadata describing an available Windows audio input device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

/// Configuration for starting a single in-RAM dictation capture session.
#[derive(Default)]
pub struct CaptureConfig {
    pub device_name: Option<String>,
    pub on_rms: Option<Box<dyn Fn(f32) + Send + 'static>>,
    pub on_first_non_zero_frame: Option<Box<dyn Fn(u64, Instant) + Send + 'static>>,
    pub on_error: Option<Box<dyn Fn(YapError) + Send + 'static>>,
}

impl CaptureConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_device_name(mut self, name: Option<String>) -> Self {
        self.device_name = name;
        self
    }

    #[must_use]
    pub fn with_rms_callback<F>(mut self, callback: F) -> Self
    where
        F: Fn(f32) + Send + 'static,
    {
        self.on_rms = Some(Box::new(callback));
        self
    }

    #[must_use]
    pub fn with_first_non_zero_callback<F>(mut self, callback: F) -> Self
    where
        F: Fn(u64, Instant) + Send + 'static,
    {
        self.on_first_non_zero_frame = Some(Box::new(callback));
        self
    }

    #[must_use]
    pub fn with_error_callback<F>(mut self, callback: F) -> Self
    where
        F: Fn(YapError) + Send + 'static,
    {
        self.on_error = Some(Box::new(callback));
        self
    }
}

/// Measured startup, stage breakdown, discontinuity, and first-frame timing for a capture session.
///
/// Compatible with `yap_core::pipeline::RecordingCaptureTiming` readiness semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureTiming {
    pub generation: u64,
    pub capture_started_at: Instant,
    pub open_latency_ms: u64,
    pub device_select_ms: u64,
    pub resampler_init_ms: u64,
    pub stream_start_ms: u64,
    pub first_frame_latency_ms: Option<u64>,
    pub first_non_zero_frame_latency_ms: Option<u64>,
    pub first_non_zero_at: Option<Instant>,
    pub device_sample_rate_hz: u32,
    pub device_channels: u16,
    pub xrun_count: u64,
}

/// Completed capture payload returned by [`ActiveRecording::stop`].
#[derive(Debug)]
pub struct CaptureOutput {
    pub audio: AudioBuffer,
    pub timing: CaptureTiming,
}

/// Tracks generation-scoped capture readiness on the first non-zero RMS audio frame.
#[derive(Debug, Clone)]
pub struct CaptureReadinessTracker {
    generation: u64,
    capture_started_at: Instant,
    open_latency_ms: u64,
    device_select_ms: u64,
    resampler_init_ms: u64,
    stream_start_ms: u64,
    first_frame_at: Option<Instant>,
    first_non_zero_at: Option<Instant>,
    reported_ready: bool,
}

impl CaptureReadinessTracker {
    #[must_use]
    pub fn new(generation: u64, capture_started_at: Instant, open_latency_ms: u64) -> Self {
        Self {
            generation,
            capture_started_at,
            open_latency_ms,
            device_select_ms: 0,
            resampler_init_ms: 0,
            stream_start_ms: 0,
            first_frame_at: None,
            first_non_zero_at: None,
            reported_ready: false,
        }
    }

    /// Updates the measured stream open latency once `stream.play()` returns.
    pub fn set_open_latency_ms(&mut self, open_latency_ms: u64) {
        self.open_latency_ms = open_latency_ms;
    }

    /// Records the stage-by-stage latency breakdown measured during `AudioRecorder::start`.
    pub fn set_stage_timings(
        &mut self,
        open_latency_ms: u64,
        device_select_ms: u64,
        resampler_init_ms: u64,
        stream_start_ms: u64,
    ) {
        self.open_latency_ms = open_latency_ms;
        self.device_select_ms = device_select_ms;
        self.resampler_init_ms = resampler_init_ms;
        self.stream_start_ms = stream_start_ms;
    }

    /// Observes an incoming frame's RMS value and returns `Some((generation, capture_started_at))`
    /// exactly once on the first non-zero RMS frame.
    pub fn observe_frame(&mut self, rms: f32, now: Instant) -> Option<(u64, Instant)> {
        if self.first_frame_at.is_none() {
            self.first_frame_at = Some(now);
        }

        if !self.reported_ready && rms.is_finite() && rms > 0.0 {
            self.reported_ready = true;
            self.first_non_zero_at = Some(now);
            return Some((self.generation, self.capture_started_at));
        }

        None
    }

    #[must_use]
    pub fn snapshot(&self, device_sample_rate_hz: u32, device_channels: u16) -> CaptureTiming {
        self.snapshot_with_xruns(device_sample_rate_hz, device_channels, 0)
    }

    #[must_use]
    pub fn snapshot_with_xruns(
        &self,
        device_sample_rate_hz: u32,
        device_channels: u16,
        xrun_count: u64,
    ) -> CaptureTiming {
        let first_frame_latency_ms = self.first_frame_at.map(|t| {
            t.saturating_duration_since(self.capture_started_at)
                .as_millis() as u64
        });
        let first_non_zero_frame_latency_ms = self.first_non_zero_at.map(|t| {
            t.saturating_duration_since(self.capture_started_at)
                .as_millis() as u64
        });

        CaptureTiming {
            generation: self.generation,
            capture_started_at: self.capture_started_at,
            open_latency_ms: self.open_latency_ms,
            device_select_ms: self.device_select_ms,
            resampler_init_ms: self.resampler_init_ms,
            stream_start_ms: self.stream_start_ms,
            first_frame_latency_ms,
            first_non_zero_frame_latency_ms,
            first_non_zero_at: self.first_non_zero_at,
            device_sample_rate_hz,
            device_channels,
            xrun_count,
        }
    }
}

/// Strictly in-RAM sample buffer used by the live WASAPI audio callback.
///
/// When the input device is not already at 16 kHz, we store downmixed mono `f32` frames during
/// capture and resample on `stop()`. This keeps `AudioRecorder::start()` free of resampler
/// table-build latency (`resampler_init_ms == 0`) and keeps the real-time WASAPI thread
/// ultra-fast (minimizing `Xrun` discontinuities). All buffers are zeroized on `Drop`.
enum CaptureBuffer {
    Direct16k {
        channels: usize,
        mono_scratch: Vec<f32>,
        samples_16k_mono: Vec<i16>,
    },
    RawMonoF32 {
        channels: usize,
        input_sample_rate_hz: u32,
        samples_mono_f32: Vec<f32>,
    },
}

impl CaptureBuffer {
    fn new(input_sample_rate_hz: u32, channels: u16) -> Self {
        let ch = usize::from(channels.max(1));
        if input_sample_rate_hz == TARGET_SAMPLE_RATE_HZ {
            Self::Direct16k {
                channels: ch,
                mono_scratch: Vec::with_capacity(1024),
                samples_16k_mono: Vec::with_capacity(TARGET_SAMPLE_RATE_HZ as usize),
            }
        } else {
            Self::RawMonoF32 {
                channels: ch,
                input_sample_rate_hz,
                samples_mono_f32: Vec::with_capacity(input_sample_rate_hz as usize),
            }
        }
    }

    fn push_interleaved_f32(&mut self, interleaved: &[f32]) {
        if interleaved.is_empty() {
            return;
        }
        match self {
            Self::Direct16k {
                channels,
                mono_scratch,
                samples_16k_mono,
            } => {
                mono_scratch.clear();
                downmix_to_mono_f32(interleaved, *channels, mono_scratch);
                samples_16k_mono.reserve(mono_scratch.len());
                for &sample in mono_scratch.iter() {
                    samples_16k_mono.push(f32_to_i16(sample));
                }
            }
            Self::RawMonoF32 {
                channels,
                samples_mono_f32,
                ..
            } => {
                downmix_to_mono_f32(interleaved, *channels, samples_mono_f32);
            }
        }
    }

    fn finish_to_16k_mono_i16(&mut self) -> Result<Vec<i16>, YapError> {
        match self {
            Self::Direct16k {
                mono_scratch,
                samples_16k_mono,
                ..
            } => {
                mono_scratch.zeroize();
                mono_scratch.clear();
                Ok(std::mem::take(samples_16k_mono))
            }
            Self::RawMonoF32 {
                input_sample_rate_hz,
                samples_mono_f32,
                ..
            } => {
                let mut raw = std::mem::take(samples_mono_f32);
                let result = if raw.is_empty() {
                    Ok(Vec::new())
                } else {
                    resample_to_16k_mono_i16(&raw, *input_sample_rate_hz, 1)
                };
                raw.zeroize();
                result
            }
        }
    }

    fn zeroize_and_clear(&mut self) {
        match self {
            Self::Direct16k {
                mono_scratch,
                samples_16k_mono,
                ..
            } => {
                mono_scratch.zeroize();
                mono_scratch.clear();
                samples_16k_mono.zeroize();
                samples_16k_mono.clear();
            }
            Self::RawMonoF32 {
                samples_mono_f32, ..
            } => {
                samples_mono_f32.zeroize();
                samples_mono_f32.clear();
            }
        }
    }
}

impl Drop for CaptureBuffer {
    fn drop(&mut self) {
        self.zeroize_and_clear();
    }
}

struct CaptureSharedState {
    buffer: CaptureBuffer,
    f32_scratch: Vec<f32>,
    readiness: CaptureReadinessTracker,
    stream_error: Option<YapError>,
    xrun_count: u64,
    cancelled: bool,
}

impl CaptureSharedState {
    fn new_for_capture(
        device_sample_rate_hz: u32,
        device_channels: u16,
        generation: u64,
        capture_started_at: Instant,
    ) -> Self {
        Self {
            buffer: CaptureBuffer::new(device_sample_rate_hz, device_channels),
            f32_scratch: Vec::with_capacity(2048),
            readiness: CaptureReadinessTracker::new(generation, capture_started_at, 0),
            stream_error: None,
            xrun_count: 0,
            cancelled: false,
        }
    }

    fn zeroize_buffers(&mut self) {
        self.buffer.zeroize_and_clear();
        self.f32_scratch.zeroize();
        self.f32_scratch.clear();
    }
}

impl Drop for CaptureSharedState {
    fn drop(&mut self) {
        self.zeroize_buffers();
    }
}

/// Handle to an active WASAPI recording stream.
///
/// Dropping this handle immediately stops the microphone stream and zeroizes buffered RAM audio.
pub struct ActiveRecording {
    stream: Option<Stream>,
    shared: Arc<Mutex<CaptureSharedState>>,
    generation: u64,
    capture_started_at: Instant,
    open_latency_ms: u64,
    device_select_ms: u64,
    resampler_init_ms: u64,
    stream_start_ms: u64,
    device_sample_rate_hz: u32,
    device_channels: u16,
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        // Close WASAPI stream first so no audio callbacks execute while zeroizing RAM.
        drop(self.stream.take());
        if let Ok(mut state) = self.shared.lock() {
            state.cancelled = true;
            state.zeroize_buffers();
        }
    }
}

impl ActiveRecording {
    #[must_use]
    pub fn open_latency_ms(&self) -> u64 {
        self.open_latency_ms
    }

    #[must_use]
    pub fn device_select_ms(&self) -> u64 {
        self.device_select_ms
    }

    #[must_use]
    pub fn resampler_init_ms(&self) -> u64 {
        self.resampler_init_ms
    }

    #[must_use]
    pub fn stream_start_ms(&self) -> u64 {
        self.stream_start_ms
    }

    #[must_use]
    pub fn device_sample_rate_hz(&self) -> u32 {
        self.device_sample_rate_hz
    }

    #[must_use]
    pub fn device_channels(&self) -> u16 {
        self.device_channels
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub fn capture_started_at(&self) -> Instant {
        self.capture_started_at
    }

    #[must_use]
    pub fn xrun_count(&self) -> u64 {
        self.shared
            .lock()
            .map(|state| state.xrun_count)
            .unwrap_or(0)
    }

    #[must_use]
    pub fn timing_snapshot(&self) -> CaptureTiming {
        match self.shared.lock() {
            Ok(state) => state.readiness.snapshot_with_xruns(
                self.device_sample_rate_hz,
                self.device_channels,
                state.xrun_count,
            ),
            Err(_) => CaptureTiming {
                generation: self.generation,
                capture_started_at: self.capture_started_at,
                open_latency_ms: self.open_latency_ms,
                device_select_ms: self.device_select_ms,
                resampler_init_ms: self.resampler_init_ms,
                stream_start_ms: self.stream_start_ms,
                first_frame_latency_ms: None,
                first_non_zero_frame_latency_ms: None,
                first_non_zero_at: None,
                device_sample_rate_hz: self.device_sample_rate_hz,
                device_channels: self.device_channels,
                xrun_count: 0,
            },
        }
    }

    #[must_use]
    pub fn stream_error(&self) -> Option<YapError> {
        self.shared
            .lock()
            .ok()
            .and_then(|state| state.stream_error.clone())
    }

    /// Stops recording, closes the WASAPI stream, resamples/flushes in RAM, and returns the
    /// 16 kHz mono PCM16 `AudioBuffer` along with capture timings.
    pub fn stop(mut self) -> Result<CaptureOutput, YapError> {
        // Drop stream before touching shared state so audio thread cannot race.
        drop(self.stream.take());
        finalize_shared_state(
            &self.shared,
            self.device_sample_rate_hz,
            self.device_channels,
        )
    }

    /// Immediately stops the WASAPI stream and zeroizes/drops all buffered audio in RAM.
    pub fn cancel(mut self) {
        drop(self.stream.take());
        if let Ok(mut state) = self.shared.lock() {
            state.cancelled = true;
            state.zeroize_buffers();
        }
    }
}

fn finalize_shared_state(
    shared: &Arc<Mutex<CaptureSharedState>>,
    device_sample_rate_hz: u32,
    device_channels: u16,
) -> Result<CaptureOutput, YapError> {
    let mut state = shared.lock().map_err(|_| {
        YapError::AudioCaptureFailed("Audio capture state lock was poisoned".into())
    })?;

    if let Some(err) = state.stream_error.take() {
        state.zeroize_buffers();
        return Err(err);
    }

    let samples = match state.buffer.finish_to_16k_mono_i16() {
        Ok(samples) => samples,
        Err(err) => {
            state.zeroize_buffers();
            return Err(err);
        }
    };

    let timing = state.readiness.snapshot_with_xruns(
        device_sample_rate_hz,
        device_channels,
        state.xrun_count,
    );
    state.f32_scratch.zeroize();
    state.f32_scratch.clear();

    Ok(CaptureOutput {
        audio: AudioBuffer::new_16k_mono(samples),
        timing,
    })
}

/// Entrypoint for listing input devices and starting WASAPI audio capture sessions.
///
/// Reuses the underlying `cpal::Host` across sessions while keeping the microphone strictly
/// closed when idle (0% idle CPU, no active mic indicator).
pub struct AudioRecorder {
    host: cpal::Host,
}

impl fmt::Debug for AudioRecorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioRecorder")
            .field("host_id", &self.host.id())
            .finish()
    }
}

impl Default for AudioRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioRecorder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            host: cpal::default_host(),
        }
    }

    /// Lists available Windows audio input devices.
    pub fn list_input_devices(&self) -> Result<Vec<AudioDeviceInfo>, YapError> {
        list_input_devices_for_host(&self.host)
    }

    /// Opens the selected (or default) WASAPI input device in shared mode and starts capturing.
    pub fn start(&self, config: CaptureConfig) -> Result<ActiveRecording, YapError> {
        let capture_started_at = Instant::now();
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);

        let device_select_started = Instant::now();
        let device = select_input_device(&self.host, config.device_name.as_deref())?;
        let supported_config = device
            .default_input_config()
            .map_err(|err| classify_cpal_error(err.kind(), err.message(), false))?;
        let device_select_ms = device_select_started.elapsed().as_millis() as u64;

        let sample_format = supported_config.sample_format();
        let device_sample_rate_hz = supported_config.sample_rate();
        let device_channels = supported_config.channels();
        if device_sample_rate_hz == 0 || device_channels == 0 {
            return Err(YapError::AudioCaptureFailed(
                "Microphone reported an invalid sample rate or channel count".into(),
            ));
        }
        let stream_config: StreamConfig = supported_config.into();

        // Resampling is deferred to `stop()` so `start()` does zero sinc-table construction.
        let resampler_init_started = Instant::now();
        let shared = Arc::new(Mutex::new(CaptureSharedState::new_for_capture(
            device_sample_rate_hz,
            device_channels,
            generation,
            capture_started_at,
        )));
        let resampler_init_ms = resampler_init_started.elapsed().as_millis() as u64;

        let err_shared = Arc::clone(&shared);
        let on_error = config.on_error;
        let error_callback = move |err: cpal::Error| {
            handle_stream_error(err, &err_shared, on_error.as_deref());
        };

        let stream_start_started = Instant::now();
        let stream = build_typed_input_stream(
            &device,
            stream_config,
            sample_format,
            Arc::clone(&shared),
            config.on_rms,
            config.on_first_non_zero_frame,
            error_callback,
        )?;

        stream
            .play()
            .map_err(|err| classify_cpal_error(err.kind(), err.message(), false))?;
        let stream_start_ms = stream_start_started.elapsed().as_millis() as u64;

        let open_latency_ms = capture_started_at.elapsed().as_millis() as u64;
        if let Ok(mut state) = shared.lock() {
            state.readiness.set_stage_timings(
                open_latency_ms,
                device_select_ms,
                resampler_init_ms,
                stream_start_ms,
            );
        }

        Ok(ActiveRecording {
            stream: Some(stream),
            shared,
            generation,
            capture_started_at,
            open_latency_ms,
            device_select_ms,
            resampler_init_ms,
            stream_start_ms,
            device_sample_rate_hz,
            device_channels,
        })
    }
}

fn handle_stream_error(
    err: cpal::Error,
    shared: &Arc<Mutex<CaptureSharedState>>,
    on_error: Option<&(dyn Fn(YapError) + Send)>,
) {
    let kind = err.kind();
    if is_non_fatal_stream_error(kind) {
        if kind == CpalErrorKind::Xrun {
            if let Ok(mut state) = shared.lock() {
                state.xrun_count = state.xrun_count.saturating_add(1);
            }
        }
        return;
    }

    let classified = classify_cpal_error(kind, err.message(), true);
    if let Ok(mut state) = shared.lock() {
        if state.stream_error.is_none() {
            state.stream_error = Some(classified.clone());
        }
    }
    if let Some(cb) = on_error {
        cb(classified);
    }
}

fn device_display_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|desc| desc.name().to_owned())
}

fn select_input_device(
    host: &cpal::Host,
    requested_name: Option<&str>,
) -> Result<cpal::Device, YapError> {
    let Some(wanted) = requested_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return host
            .default_input_device()
            .ok_or(YapError::MicrophoneNotFound);
    };

    let devices = host
        .input_devices()
        .map_err(|err| classify_cpal_error(err.kind(), err.message(), false))?;

    let mut case_insensitive_match = None;
    for device in devices {
        if let Some(name) = device_display_name(&device) {
            if name == wanted {
                return Ok(device);
            }
            if case_insensitive_match.is_none() && name.eq_ignore_ascii_case(wanted) {
                case_insensitive_match = Some(device);
            }
        }
    }

    case_insensitive_match.ok_or(YapError::MicrophoneNotFound)
}

fn handle_f32_samples(
    samples: &[f32],
    shared: &Arc<Mutex<CaptureSharedState>>,
    on_rms: Option<&(dyn Fn(f32) + Send)>,
    on_first_non_zero: Option<&(dyn Fn(u64, Instant) + Send)>,
) {
    let rms = calculate_rms_f32(samples);
    let now = Instant::now();

    let ready_event = {
        let Ok(mut state) = shared.lock() else {
            return;
        };
        if state.cancelled || state.stream_error.is_some() {
            return;
        }
        state.buffer.push_interleaved_f32(samples);
        state.readiness.observe_frame(rms, now)
    };

    if let Some(cb) = on_rms {
        cb(rms);
    }
    if let (Some((generation, started_at)), Some(cb)) = (ready_event, on_first_non_zero) {
        cb(generation, started_at);
    }
}

fn handle_converted_samples<T>(
    samples: &[T],
    shared: &Arc<Mutex<CaptureSharedState>>,
    on_rms: Option<&(dyn Fn(f32) + Send)>,
    on_first_non_zero: Option<&(dyn Fn(u64, Instant) + Send)>,
) where
    T: Sample + Copy,
    f32: FromSample<T>,
{
    let now = Instant::now();
    let (rms, ready_event) = {
        let Ok(mut state) = shared.lock() else {
            return;
        };
        if state.cancelled || state.stream_error.is_some() {
            return;
        }

        let CaptureSharedState {
            ref mut buffer,
            ref mut f32_scratch,
            ref mut readiness,
            ..
        } = *state;

        f32_scratch.clear();
        f32_scratch.reserve(samples.len());
        for &sample in samples {
            f32_scratch.push(sample.to_sample::<f32>());
        }

        let rms = calculate_rms_f32(f32_scratch);
        buffer.push_interleaved_f32(f32_scratch);
        let ready = readiness.observe_frame(rms, now);
        (rms, ready)
    };

    if let Some(cb) = on_rms {
        cb(rms);
    }
    if let (Some((generation, started_at)), Some(cb)) = (ready_event, on_first_non_zero) {
        cb(generation, started_at);
    }
}

fn build_typed_input_stream<E>(
    device: &cpal::Device,
    stream_config: StreamConfig,
    sample_format: SampleFormat,
    shared: Arc<Mutex<CaptureSharedState>>,
    on_rms: Option<Box<dyn Fn(f32) + Send + 'static>>,
    on_first_non_zero: Option<Box<dyn Fn(u64, Instant) + Send + 'static>>,
    error_callback: E,
) -> Result<Stream, YapError>
where
    E: FnMut(cpal::Error) + Send + 'static,
{
    let result = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            stream_config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                handle_f32_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            stream_config,
            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::I32 => device.build_input_stream(
            stream_config,
            move |data: &[i32], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            stream_config,
            move |data: &[u16], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::I8 => device.build_input_stream(
            stream_config,
            move |data: &[i8], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::U8 => device.build_input_stream(
            stream_config,
            move |data: &[u8], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::I24 => device.build_input_stream(
            stream_config,
            move |data: &[cpal::I24], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::U32 => device.build_input_stream(
            stream_config,
            move |data: &[u32], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        SampleFormat::F64 => device.build_input_stream(
            stream_config,
            move |data: &[f64], _: &cpal::InputCallbackInfo| {
                handle_converted_samples(
                    data,
                    &shared,
                    on_rms.as_deref(),
                    on_first_non_zero.as_deref(),
                );
            },
            error_callback,
            None,
        ),
        other => {
            return Err(YapError::AudioCaptureFailed(format!(
                "Unsupported microphone sample format: {other:?}"
            )));
        }
    };

    result.map_err(|err| classify_cpal_error(err.kind(), err.message(), false))
}

fn list_input_devices_for_host(host: &cpal::Host) -> Result<Vec<AudioDeviceInfo>, YapError> {
    let default_name = host
        .default_input_device()
        .and_then(|dev| device_display_name(&dev));

    let devices = host
        .input_devices()
        .map_err(|err| classify_cpal_error(err.kind(), err.message(), false))?;

    let mut out = Vec::new();
    for device in devices {
        if let Some(name) = device_display_name(&device) {
            let is_default = default_name
                .as_deref()
                .is_some_and(|default| default == name);
            out.push(AudioDeviceInfo { name, is_default });
        }
    }
    Ok(out)
}

/// Lists available audio input devices on the default host (WASAPI on Windows).
pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, YapError> {
    let host = cpal::default_host();
    list_input_devices_for_host(&host)
}

/// Convenience helper to start recording on the default or named device with a live RMS callback.
pub fn start_recording<F>(device_name: Option<&str>, on_rms: F) -> Result<ActiveRecording, YapError>
where
    F: Fn(f32) + Send + 'static,
{
    let config = CaptureConfig::new()
        .with_device_name(device_name.map(str::to_owned))
        .with_rms_callback(on_rms);
    AudioRecorder::new().start(config)
}

/// Returns `true` for recoverable stream notifications that must NOT abort an active recording.
///
/// On Windows WASAPI, `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY` is emitted routinely as
/// [`CpalErrorKind::Xrun`] while audio capture continues normally; similarly `RealtimeDenied`
/// and `DeviceChanged` leave the stream running cleanly.
#[must_use]
pub const fn is_non_fatal_stream_error(kind: CpalErrorKind) -> bool {
    matches!(
        kind,
        CpalErrorKind::Xrun | CpalErrorKind::RealtimeDenied | CpalErrorKind::DeviceChanged
    )
}

/// Maps `cpal` error kind + OS error description into a privacy-safe, user-actionable [`YapError`].
#[must_use]
pub fn classify_cpal_error(
    kind: CpalErrorKind,
    message: Option<&str>,
    during_stream: bool,
) -> YapError {
    if let Some(msg) = message {
        let lower = msg.to_ascii_lowercase();
        if lower.contains("0x80070005")
            || lower.contains("e_accessdenied")
            || lower.contains("access is denied")
            || lower.contains("permission")
            || lower.contains("privacy")
        {
            return YapError::MicrophonePermissionDenied;
        }
        if lower.contains("0x88890004")
            || lower.contains("audclnt_e_device_invalidated")
            || lower.contains("device invalidated")
            || lower.contains("disconnected")
            || lower.contains("unplugged")
        {
            return YapError::MicrophoneDisconnected;
        }
    }

    match kind {
        CpalErrorKind::PermissionDenied => YapError::MicrophonePermissionDenied,
        CpalErrorKind::DeviceNotAvailable => {
            if during_stream {
                YapError::MicrophoneDisconnected
            } else {
                YapError::MicrophoneNotFound
            }
        }
        CpalErrorKind::StreamInvalidated => YapError::MicrophoneDisconnected,
        CpalErrorKind::DeviceBusy => YapError::AudioCaptureFailed(
            "Microphone is currently in use by another app in exclusive mode".into(),
        ),
        CpalErrorKind::HostUnavailable => {
            YapError::AudioCaptureFailed("Windows audio service (WASAPI) is unavailable".into())
        }
        CpalErrorKind::UnsupportedConfig => {
            YapError::AudioCaptureFailed("Microphone audio configuration is not supported".into())
        }
        CpalErrorKind::InvalidInput => {
            YapError::AudioCaptureFailed("Invalid audio capture parameters".into())
        }
        other => match message.map(str::trim).filter(|m| !m.is_empty()) {
            Some(detail) => {
                // Keep diagnostic detail bounded and single-line (no sensitive user data ever).
                let sanitized: String = detail
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .take(160)
                    .collect();
                YapError::AudioCaptureFailed(format!(
                    "Audio capture failed ({other:?}): {sanitized}"
                ))
            }
            None => YapError::AudioCaptureFailed(format!("Audio capture failed ({other:?})")),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn classifies_missing_permission_and_disconnected_cpal_errors() {
        assert_eq!(
            classify_cpal_error(CpalErrorKind::DeviceNotAvailable, None, false),
            YapError::MicrophoneNotFound
        );
        assert_eq!(
            classify_cpal_error(CpalErrorKind::DeviceNotAvailable, None, true),
            YapError::MicrophoneDisconnected
        );
        assert_eq!(
            classify_cpal_error(CpalErrorKind::PermissionDenied, None, false),
            YapError::MicrophonePermissionDenied
        );
        assert_eq!(
            classify_cpal_error(
                CpalErrorKind::UnsupportedConfig,
                Some("HRESULT 0x80070005: Access is denied"),
                false
            ),
            YapError::MicrophonePermissionDenied
        );
        assert_eq!(
            classify_cpal_error(
                CpalErrorKind::StreamInvalidated,
                Some("AUDCLNT_E_DEVICE_INVALIDATED (0x88890004)"),
                true
            ),
            YapError::MicrophoneDisconnected
        );
        assert!(matches!(
            classify_cpal_error(
                CpalErrorKind::DeviceBusy,
                Some("device in exclusive mode"),
                false
            ),
            YapError::AudioCaptureFailed(_)
        ));
        let fallback = classify_cpal_error(
            CpalErrorKind::BackendError,
            Some("WASAPI error 0x1234"),
            true,
        );
        match fallback {
            YapError::AudioCaptureFailed(msg) => {
                assert!(
                    msg.contains("BackendError") && msg.contains("0x1234"),
                    "fatal fallback error must preserve kind and sanitized detail, got: {msg}"
                );
            }
            other => panic!("expected AudioCaptureFailed, got {other:?}"),
        }
    }

    #[test]
    fn xrun_and_recoverable_notifications_are_non_fatal_and_do_not_abort_capture() {
        assert!(is_non_fatal_stream_error(CpalErrorKind::Xrun));
        assert!(is_non_fatal_stream_error(CpalErrorKind::RealtimeDenied));
        assert!(is_non_fatal_stream_error(CpalErrorKind::DeviceChanged));
        assert!(!is_non_fatal_stream_error(CpalErrorKind::StreamInvalidated));
        assert!(!is_non_fatal_stream_error(
            CpalErrorKind::DeviceNotAvailable
        ));
        assert!(!is_non_fatal_stream_error(CpalErrorKind::PermissionDenied));

        let started_at = Instant::now();
        let shared = Arc::new(Mutex::new(CaptureSharedState::new_for_capture(
            48_000, 1, 1, started_at,
        )));

        let error_fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let error_fired_clone = Arc::clone(&error_fired);
        let on_error: Option<Box<dyn Fn(YapError) + Send + 'static>> = Some(Box::new(move |_| {
            error_fired_clone.store(true, Ordering::SeqCst);
        }));

        // Push audio before Xrun.
        let tone: Vec<f32> = (0..480)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();
        handle_f32_samples(&tone, &shared, None, None);

        // Emit WASAPI non-fatal Xrun (AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY) + RealtimeDenied.
        handle_stream_error(
            cpal::Error::new(CpalErrorKind::Xrun),
            &shared,
            on_error.as_deref(),
        );
        handle_stream_error(
            cpal::Error::new(CpalErrorKind::RealtimeDenied),
            &shared,
            on_error.as_deref(),
        );

        // Push more audio after Xrun — must still be captured!
        handle_f32_samples(&tone, &shared, None, None);

        assert!(
            !error_fired.load(Ordering::SeqCst),
            "non-fatal Xrun/RealtimeDenied must not invoke fatal on_error callback"
        );
        {
            let state = shared.lock().unwrap();
            assert_eq!(state.stream_error, None);
            assert_eq!(state.xrun_count, 1);
        }

        // Finalizing must succeed and contain resampled audio from both chunks (~320 samples at 16 kHz).
        let output = finalize_shared_state(&shared, 48_000, 1).expect("capture must survive Xrun");
        assert_eq!(output.timing.xrun_count, 1);
        assert!(
            output.audio.samples_16k_mono.len() >= 300,
            "expected >= 300 resampled samples after Xrun, got {}",
            output.audio.samples_16k_mono.len()
        );
    }

    #[test]
    fn fatal_stream_error_aborts_capture_and_invokes_callback() {
        let started_at = Instant::now();
        let shared = Arc::new(Mutex::new(CaptureSharedState::new_for_capture(
            48_000, 1, 2, started_at,
        )));

        let error_fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let error_fired_clone = Arc::clone(&error_fired);
        let on_error: Option<Box<dyn Fn(YapError) + Send + 'static>> = Some(Box::new(move |_| {
            error_fired_clone.store(true, Ordering::SeqCst);
        }));

        handle_stream_error(
            cpal::Error::new(CpalErrorKind::StreamInvalidated),
            &shared,
            on_error.as_deref(),
        );

        assert!(error_fired.load(Ordering::SeqCst));
        let err = finalize_shared_state(&shared, 48_000, 1)
            .expect_err("fatal StreamInvalidated must fail stop()");
        assert_eq!(err, YapError::MicrophoneDisconnected);
    }

    #[test]
    fn readiness_tracker_fires_once_on_first_non_zero_frame() {
        let t0 = Instant::now();
        let mut tracker = CaptureReadinessTracker::new(7, t0, 24);
        tracker.set_stage_timings(24, 5, 0, 19);

        // Leading silence records first_frame_latency_ms but NOT readiness.
        assert_eq!(
            tracker.observe_frame(0.0, t0 + Duration::from_millis(30)),
            None
        );
        assert_eq!(
            tracker.observe_frame(0.0, t0 + Duration::from_millis(45)),
            None
        );

        let snap_silent = tracker.snapshot_with_xruns(48_000, 2, 2);
        assert_eq!(snap_silent.open_latency_ms, 24);
        assert_eq!(snap_silent.device_select_ms, 5);
        assert_eq!(snap_silent.resampler_init_ms, 0);
        assert_eq!(snap_silent.stream_start_ms, 19);
        assert_eq!(snap_silent.xrun_count, 2);
        assert_eq!(snap_silent.first_frame_latency_ms, Some(30));
        assert_eq!(snap_silent.first_non_zero_frame_latency_ms, None);

        // First non-zero RMS fires readiness once with (generation, capture_started_at).
        let ready = tracker.observe_frame(0.08, t0 + Duration::from_millis(62));
        assert_eq!(ready, Some((7, t0)));

        // Subsequent non-zero frames do not fire readiness again.
        assert_eq!(
            tracker.observe_frame(0.25, t0 + Duration::from_millis(80)),
            None
        );

        let snap_ready = tracker.snapshot(48_000, 2);
        assert_eq!(snap_ready.first_non_zero_frame_latency_ms, Some(62));
        assert_eq!(
            snap_ready.first_non_zero_at,
            Some(t0 + Duration::from_millis(62))
        );
    }

    #[test]
    fn readiness_tracker_ignores_nan_and_integrates_with_core_recording_timing() {
        use yap_core::pipeline::RecordingCaptureTiming;

        let t0 = Instant::now();
        let mut core_timing = RecordingCaptureTiming::new();
        let gen = core_timing.prepare();
        core_timing.start(1000, gen);

        let mut tracker = CaptureReadinessTracker::new(gen, t0, 18);
        assert_eq!(
            tracker.observe_frame(f32::NAN, t0 + Duration::from_millis(10)),
            None
        );
        assert_eq!(
            tracker.observe_frame(-0.5, t0 + Duration::from_millis(15)),
            None
        );
        assert_eq!(core_timing.recording_start_if_ready(0.0), None);

        let ready = tracker.observe_frame(0.15, t0 + Duration::from_millis(40));
        let core_ready = core_timing.recording_start_if_ready(0.15);
        assert_eq!(ready, Some((gen, t0)));
        assert!(core_ready.is_some());
        assert_eq!(core_ready.unwrap().generation, gen);
    }

    #[test]
    fn list_input_devices_never_panics() {
        let _ = list_input_devices();
    }

    #[test]
    fn nonexistent_device_name_returns_microphone_not_found() {
        let err = AudioRecorder::new()
            .start(
                CaptureConfig::new()
                    .with_device_name(Some("__yap_nonexistent_test_microphone_9999__".to_owned())),
            )
            .err()
            .expect("expected error for nonexistent device");
        assert_eq!(err, YapError::MicrophoneNotFound);
    }
}
