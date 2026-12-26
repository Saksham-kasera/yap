//! High-quality resampling to 16 kHz mono PCM16 with fast pass-through when already at 16 kHz.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};
use yap_core::traits::{YapError, TARGET_SAMPLE_RATE_HZ};
use zeroize::Zeroize;

use crate::rms::downmix_to_mono_f32;

const RESAMPLER_CHUNK_FRAMES: usize = 1024;

/// Converts a normalized `f32` sample in `[-1.0, 1.0]` into signed 16-bit PCM.
#[must_use]
pub fn f32_to_i16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    let clamped = sample.clamp(-1.0, 1.0);
    if clamped >= 1.0 {
        i16::MAX
    } else if clamped <= -1.0 {
        i16::MIN
    } else {
        (clamped * 32_767.0).round() as i16
    }
}

struct RubatoState {
    resampler: Async<f32>,
    pending_mono: Vec<f32>,
    out_scratch: Vec<f32>,
    delay_remaining: usize,
    total_input_frames: usize,
    emitted_output_frames: usize,
}

impl Drop for RubatoState {
    fn drop(&mut self) {
        self.pending_mono.zeroize();
        self.out_scratch.zeroize();
    }
}

enum ResamplerMode {
    Passthrough,
    Rubato(Box<RubatoState>),
}

/// Streaming downmixer + resampler converting arbitrary input sample rates/channels into
/// 16 kHz mono PCM16 (`i16`).
///
/// All internal audio scratch buffers are zeroized on `Drop`.
pub struct MonoResampler {
    input_sample_rate_hz: u32,
    channels: usize,
    mono_scratch: Vec<f32>,
    mode: ResamplerMode,
}

impl Drop for MonoResampler {
    fn drop(&mut self) {
        self.mono_scratch.zeroize();
    }
}

impl MonoResampler {
    /// Creates a new `MonoResampler` targeting `TARGET_SAMPLE_RATE_HZ` (16 kHz) mono output.
    pub fn new(input_sample_rate_hz: u32, channels: u16) -> Result<Self, YapError> {
        if input_sample_rate_hz == 0 {
            return Err(YapError::AudioCaptureFailed(
                "Input sample rate must be greater than 0 Hz".into(),
            ));
        }
        if channels == 0 {
            return Err(YapError::AudioCaptureFailed(
                "Input channel count must be greater than 0".into(),
            ));
        }

        let mode = if input_sample_rate_hz == TARGET_SAMPLE_RATE_HZ {
            ResamplerMode::Passthrough
        } else {
            let ratio = f64::from(TARGET_SAMPLE_RATE_HZ) / f64::from(input_sample_rate_hz);
            let params = SincInterpolationParameters {
                sinc_len: 64,
                f_cutoff: Some(0.925),
                interpolation: SincInterpolationType::Linear,
                oversampling_factor: 64,
                window: WindowFunction::BlackmanHarris2,
            };
            let resampler = Async::<f32>::new_sinc(
                ratio,
                1.1,
                &params,
                RESAMPLER_CHUNK_FRAMES,
                1,
                FixedAsync::Input,
            )
            .map_err(|err| {
                YapError::AudioCaptureFailed(format!("Failed to initialize resampler: {err}"))
            })?;

            let max_out = resampler.output_frames_max();
            let delay_remaining = resampler.output_delay();

            ResamplerMode::Rubato(Box::new(RubatoState {
                resampler,
                pending_mono: Vec::with_capacity(RESAMPLER_CHUNK_FRAMES * 2),
                out_scratch: vec![0.0_f32; max_out],
                delay_remaining,
                total_input_frames: 0,
                emitted_output_frames: 0,
            }))
        };

        Ok(Self {
            input_sample_rate_hz,
            channels: usize::from(channels),
            mono_scratch: Vec::with_capacity(RESAMPLER_CHUNK_FRAMES),
            mode,
        })
    }

    /// Returns `true` when input is already at 16 kHz and uses the zero-overhead pass-through path.
    #[must_use]
    pub fn is_passthrough(&self) -> bool {
        matches!(self.mode, ResamplerMode::Passthrough)
    }

    /// Pushes interleaved `f32` frames from the capture stream and appends resampled 16 kHz mono
    /// PCM16 samples to `out_i16`.
    pub fn push_interleaved_f32(
        &mut self,
        interleaved: &[f32],
        out_i16: &mut Vec<i16>,
    ) -> Result<(), YapError> {
        if interleaved.is_empty() {
            return Ok(());
        }

        match &mut self.mode {
            ResamplerMode::Passthrough => {
                self.mono_scratch.clear();
                downmix_to_mono_f32(interleaved, self.channels, &mut self.mono_scratch);
                out_i16.reserve(self.mono_scratch.len());
                for &sample in &self.mono_scratch {
                    out_i16.push(f32_to_i16(sample));
                }
                Ok(())
            }
            ResamplerMode::Rubato(state) => {
                let before = state.pending_mono.len();
                downmix_to_mono_f32(interleaved, self.channels, &mut state.pending_mono);
                let added_frames = state.pending_mono.len() - before;
                state.total_input_frames += added_frames;

                process_full_chunks(state, out_i16)
            }
        }
    }

    /// Flushes any remaining buffered frames at recording end so the last word is never cut off.
    pub fn finish(&mut self, out_i16: &mut Vec<i16>) -> Result<(), YapError> {
        let ResamplerMode::Rubato(state) = &mut self.mode else {
            return Ok(());
        };

        if state.total_input_frames == 0 {
            return Ok(());
        }

        let expected_total_out = ((state.total_input_frames as f64)
            * f64::from(TARGET_SAMPLE_RATE_HZ)
            / f64::from(self.input_sample_rate_hz))
        .round() as usize;

        // First flush any partial pending input chunk using `partial_len`.
        let needed = state.resampler.input_frames_next();
        if !state.pending_mono.is_empty() {
            let partial_len = state.pending_mono.len().min(needed);
            state.pending_mono.resize(needed, 0.0);
            process_one_chunk(state, Some(partial_len), out_i16, Some(expected_total_out))?;
            state.pending_mono.zeroize();
            state.pending_mono.clear();
        }

        // Flush remaining filter delay with zero chunks until we reach `expected_total_out`.
        let zero_chunk = vec![0.0_f32; needed];
        let mut guard_iterations = 0usize;
        while state.emitted_output_frames < expected_total_out && guard_iterations < 16 {
            guard_iterations += 1;
            let in_adapter = InterleavedSlice::new(&zero_chunk, 1, needed).map_err(|err| {
                YapError::AudioCaptureFailed(format!("Resampler input adapter error: {err}"))
            })?;
            let out_len = state.out_scratch.len();
            let mut out_adapter = InterleavedSlice::new_mut(&mut state.out_scratch, 1, out_len)
                .map_err(|err| {
                    YapError::AudioCaptureFailed(format!("Resampler output adapter error: {err}"))
                })?;
            let (_, out_frames) = state
                .resampler
                .process_into_buffer(&in_adapter, &mut out_adapter, None)
                .map_err(|err| {
                    YapError::AudioCaptureFailed(format!("Resampler flush error: {err}"))
                })?;

            emit_resampled_frames(state, out_frames, out_i16, Some(expected_total_out));
        }

        Ok(())
    }
}

fn process_full_chunks(state: &mut RubatoState, out_i16: &mut Vec<i16>) -> Result<(), YapError> {
    let mut consumed_total = 0usize;
    loop {
        let needed = state.resampler.input_frames_next();
        if state.pending_mono.len() - consumed_total < needed {
            break;
        }
        let slice = &state.pending_mono[consumed_total..consumed_total + needed];
        let in_adapter = InterleavedSlice::new(slice, 1, needed).map_err(|err| {
            YapError::AudioCaptureFailed(format!("Resampler input adapter error: {err}"))
        })?;
        let out_len = state.out_scratch.len();
        let mut out_adapter = InterleavedSlice::new_mut(&mut state.out_scratch, 1, out_len)
            .map_err(|err| {
                YapError::AudioCaptureFailed(format!("Resampler output adapter error: {err}"))
            })?;
        let (in_frames, out_frames) = state
            .resampler
            .process_into_buffer(&in_adapter, &mut out_adapter, None)
            .map_err(|err| YapError::AudioCaptureFailed(format!("Resampler error: {err}")))?;

        consumed_total += in_frames;
        emit_resampled_frames(state, out_frames, out_i16, None);
    }

    if consumed_total > 0 {
        state.pending_mono.drain(..consumed_total);
    }

    Ok(())
}

fn process_one_chunk(
    state: &mut RubatoState,
    partial_len: Option<usize>,
    out_i16: &mut Vec<i16>,
    max_total_out: Option<usize>,
) -> Result<(), YapError> {
    let frames = state.pending_mono.len();
    let in_adapter = InterleavedSlice::new(&state.pending_mono, 1, frames).map_err(|err| {
        YapError::AudioCaptureFailed(format!("Resampler input adapter error: {err}"))
    })?;
    let out_len = state.out_scratch.len();
    let mut out_adapter =
        InterleavedSlice::new_mut(&mut state.out_scratch, 1, out_len).map_err(|err| {
            YapError::AudioCaptureFailed(format!("Resampler output adapter error: {err}"))
        })?;
    let indexing = partial_len.map(|len| Indexing::new().partial_len(len));
    let (_, out_frames) = state
        .resampler
        .process_into_buffer(&in_adapter, &mut out_adapter, indexing.as_ref())
        .map_err(|err| {
            YapError::AudioCaptureFailed(format!("Resampler final chunk error: {err}"))
        })?;

    emit_resampled_frames(state, out_frames, out_i16, max_total_out);
    Ok(())
}

fn emit_resampled_frames(
    state: &mut RubatoState,
    out_frames: usize,
    out_i16: &mut Vec<i16>,
    max_total_out: Option<usize>,
) {
    let skip = state.delay_remaining.min(out_frames);
    state.delay_remaining -= skip;
    let available = out_frames - skip;
    if available == 0 {
        return;
    }

    let to_emit = match max_total_out {
        Some(limit) => available.min(limit.saturating_sub(state.emitted_output_frames)),
        None => available,
    };

    out_i16.reserve(to_emit);
    for &sample in &state.out_scratch[skip..skip + to_emit] {
        out_i16.push(f32_to_i16(sample));
    }
    state.emitted_output_frames += to_emit;
}

/// One-shot helper that downmixes and resamples interleaved `f32` audio to 16 kHz mono PCM16.
pub fn resample_to_16k_mono_i16(
    interleaved_f32: &[f32],
    input_sample_rate_hz: u32,
    channels: u16,
) -> Result<Vec<i16>, YapError> {
    let mut resampler = MonoResampler::new(input_sample_rate_hz, channels)?;
    let frames = if channels > 0 {
        interleaved_f32.len() / usize::from(channels)
    } else {
        0
    };
    let approx_out = if input_sample_rate_hz > 0 {
        ((frames as u64) * u64::from(TARGET_SAMPLE_RATE_HZ) / u64::from(input_sample_rate_hz))
            as usize
    } else {
        0
    };
    let mut out = Vec::with_capacity(approx_out + 64);
    resampler.push_interleaved_f32(interleaved_f32, &mut out)?;
    resampler.finish(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Estimates the dominant tone frequency in Hz via zero-crossing rate on the steady interior
    /// of a sine signal.
    fn estimate_sine_frequency_hz(samples: &[i16], sample_rate_hz: u32) -> f64 {
        let trim = samples.len() / 10;
        let interior = &samples[trim..samples.len().saturating_sub(trim)];
        let mut rising_crossings = 0usize;
        for window in interior.windows(2) {
            if window[0] <= 0 && window[1] > 0 {
                rising_crossings += 1;
            }
        }
        let duration_secs = interior.len() as f64 / f64::from(sample_rate_hz);
        rising_crossings as f64 / duration_secs
    }

    #[test]
    fn passthrough_16k_mono_preserves_length_and_values() {
        let mut resampler = MonoResampler::new(TARGET_SAMPLE_RATE_HZ, 1).unwrap();
        assert!(resampler.is_passthrough());

        let input = vec![0.0_f32, 0.5, -0.5, 1.0, -1.0];
        let mut out = Vec::new();
        resampler.push_interleaved_f32(&input, &mut out).unwrap();
        resampler.finish(&mut out).unwrap();

        assert_eq!(out.len(), input.len());
        assert_eq!(out[0], 0);
        assert!(out[1] > 16_000 && out[1] < 16_500);
        assert!(out[2] < -16_000 && out[2] > -16_500);
        assert_eq!(out[3], i16::MAX);
        assert!(out[4] <= -32_767);
    }

    #[test]
    fn resamples_48k_stereo_440hz_sine_to_16k_mono_with_accurate_length_and_frequency() {
        let input_rate = 48_000_u32;
        let freq_hz = 440.0_f64;
        let duration_secs = 1.0_f64;
        let total_frames = (f64::from(input_rate) * duration_secs) as usize;

        let mut interleaved = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let t = i as f64 / f64::from(input_rate);
            let s = (2.0 * std::f64::consts::PI * freq_hz * t).sin() as f32 * 0.8;
            interleaved.push(s);
            interleaved.push(s);
        }

        let resampled = resample_to_16k_mono_i16(&interleaved, input_rate, 2).unwrap();

        // Expect ~16,000 samples (allow small filter edge tolerance).
        let expected_len = TARGET_SAMPLE_RATE_HZ as isize;
        let diff = (resampled.len() as isize - expected_len).abs();
        assert!(
            diff <= 320,
            "expected ~{expected_len} samples, got {} (diff={diff})",
            resampled.len()
        );

        let estimated_hz = estimate_sine_frequency_hz(&resampled, TARGET_SAMPLE_RATE_HZ);
        assert!(
            (estimated_hz - freq_hz).abs() < 5.0,
            "expected ~{freq_hz} Hz, measured {estimated_hz:.2} Hz"
        );
    }

    #[test]
    fn resamples_44100_mono_streaming_irregular_chunks_accurately() {
        let input_rate = 44_100_u32;
        let freq_hz = 660.0_f64;
        let total_frames = 44_100usize;
        let input: Vec<f32> = (0..total_frames)
            .map(|i| {
                let t = i as f64 / f64::from(input_rate);
                (2.0 * std::f64::consts::PI * freq_hz * t).sin() as f32 * 0.75
            })
            .collect();

        let mut resampler = MonoResampler::new(input_rate, 1).unwrap();
        assert!(!resampler.is_passthrough());

        let mut out = Vec::new();
        let chunk_sizes = [128, 377, 1024, 513, 2048];
        let mut cursor = 0usize;
        let mut step = 0usize;
        while cursor < input.len() {
            let n = chunk_sizes[step % chunk_sizes.len()].min(input.len() - cursor);
            resampler
                .push_interleaved_f32(&input[cursor..cursor + n], &mut out)
                .unwrap();
            cursor += n;
            step += 1;
        }
        resampler.finish(&mut out).unwrap();

        let diff = (out.len() as isize - TARGET_SAMPLE_RATE_HZ as isize).abs();
        assert!(
            diff <= 400,
            "expected ~{TARGET_SAMPLE_RATE_HZ} samples, got {} (diff={diff})",
            out.len()
        );

        let estimated_hz = estimate_sine_frequency_hz(&out, TARGET_SAMPLE_RATE_HZ);
        assert!(
            (estimated_hz - freq_hz).abs() < 6.0,
            "expected ~{freq_hz} Hz, measured {estimated_hz:.2} Hz"
        );
    }

    #[test]
    fn passthrough_16k_stereo_downmixes_to_mono_without_resampling() {
        let mut resampler = MonoResampler::new(TARGET_SAMPLE_RATE_HZ, 2).unwrap();
        assert!(resampler.is_passthrough());

        let stereo = vec![1.0_f32, 0.0, -1.0, 1.0, -0.5, -0.5];
        let mut out = Vec::new();
        resampler.push_interleaved_f32(&stereo, &mut out).unwrap();
        resampler.finish(&mut out).unwrap();

        assert_eq!(out.len(), 3);
        assert!(out[0] > 16_000 && out[0] < 16_500);
        assert_eq!(out[1], 0);
        assert!(out[2] < -16_000 && out[2] > -16_500);
    }

    #[test]
    fn resamples_short_sub_chunk_clip_without_truncating_to_zero() {
        // 480 frames at 48 kHz = 10 ms (< RESAMPLER_CHUNK_FRAMES = 1024) -> ~160 frames at 16 kHz.
        let input_rate = 48_000_u32;
        let frames = 480usize;
        let input: Vec<f32> = (0..frames)
            .map(|i| {
                let t = i as f64 / f64::from(input_rate);
                (2.0 * std::f64::consts::PI * 500.0 * t).sin() as f32 * 0.7
            })
            .collect();

        let out = resample_to_16k_mono_i16(&input, input_rate, 1).unwrap();
        let diff = (out.len() as isize - 160).abs();
        assert!(
            diff <= 8,
            "expected ~160 samples for 10 ms clip, got {}",
            out.len()
        );
        assert!(
            out.iter().any(|&s| s.abs() > 1_000),
            "short clip output should retain signal energy"
        );
    }

    #[test]
    fn resampler_initialization_is_fast() {
        let start = std::time::Instant::now();
        let r48 = MonoResampler::new(48_000, 2).unwrap();
        let r44 = MonoResampler::new(44_100, 1).unwrap();
        let elapsed_ms = start.elapsed().as_millis();
        assert!(!r48.is_passthrough());
        assert!(!r44.is_passthrough());
        assert!(
            elapsed_ms < 250,
            "resampler init took unexpectedly long: {elapsed_ms} ms"
        );
    }

    #[test]
    fn rejects_zero_sample_rate_or_zero_channels() {
        assert!(matches!(
            MonoResampler::new(0, 1),
            Err(YapError::AudioCaptureFailed(_))
        ));
        assert!(matches!(
            MonoResampler::new(48_000, 0),
            Err(YapError::AudioCaptureFailed(_))
        ));
    }
}
