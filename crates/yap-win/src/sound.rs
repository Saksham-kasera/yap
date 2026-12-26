//! Ultra-lightweight in-memory synthesized audio cues played asynchronously via Win32 `PlaySoundW`.
//!
//! Privacy & performance invariants:
//! - Zero disk files: WAV buffers are synthesized in RAM on first use and cached statically
//!   (< 5 KB per cue, < 16 KB total).
//! - Non-blocking: plays with `SND_MEMORY | SND_ASYNC | SND_NODEFAULT` so hotkey-to-record
//!   latency is never impacted.

use std::f32::consts::PI;
use std::sync::OnceLock;

const SAMPLE_RATE_HZ: u32 = 24_000;

/// Distinct audio feedback cues for Yap dictation lifecycle events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundCue {
    Start,
    Stop,
    Cancel,
    Done,
    Error,
}

static CUE_START: OnceLock<Vec<u8>> = OnceLock::new();
static CUE_STOP: OnceLock<Vec<u8>> = OnceLock::new();
static CUE_CANCEL: OnceLock<Vec<u8>> = OnceLock::new();
static CUE_DONE: OnceLock<Vec<u8>> = OnceLock::new();
static CUE_ERROR: OnceLock<Vec<u8>> = OnceLock::new();

fn cached_cue_wav(cue: SoundCue) -> &'static [u8] {
    let slot = match cue {
        SoundCue::Start => &CUE_START,
        SoundCue::Stop => &CUE_STOP,
        SoundCue::Cancel => &CUE_CANCEL,
        SoundCue::Done => &CUE_DONE,
        SoundCue::Error => &CUE_ERROR,
    };
    slot.get_or_init(|| build_cue_wav(cue)).as_slice()
}

/// Synthesizes a short (<85 ms), click-free 16-bit PCM mono WAV buffer in RAM for `cue`.
#[must_use]
pub fn build_cue_wav(cue: SoundCue) -> Vec<u8> {
    let samples = match cue {
        SoundCue::Start => synthesize_glide(56, 523.25, 783.99, 0.22, 0.16),
        SoundCue::Stop => synthesize_glide(50, 659.25, 440.00, 0.18, 0.10),
        SoundCue::Cancel => synthesize_glide(62, 392.00, 261.63, 0.18, 0.08),
        SoundCue::Done => synthesize_two_note(76, 659.25, 987.77, 0.20, 0.18),
        SoundCue::Error => synthesize_double_bump(80, 293.66, 220.00, 0.22),
    };
    encode_pcm16_mono_wav(&samples, SAMPLE_RATE_HZ)
}

/// Plays `cue` asynchronously if `enabled` is `true`; no-op when `enabled` is `false`.
pub fn play_cue(cue: SoundCue, enabled: bool) {
    if !enabled {
        return;
    }

    let wav = cached_cue_wav(cue);
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

        // SAFETY: `wav` is stored in a `'static` `OnceLock<Vec<u8>>` so its RIFF/WAVE bytes
        // stay valid and unmoved for the entire duration of asynchronous `SND_MEMORY` playback.
        let _ = unsafe {
            PlaySoundW(
                PCWSTR(wav.as_ptr().cast::<u16>()),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            )
        };
    }
    #[cfg(not(windows))]
    {
        let _ = wav;
    }
}

/// Smooth raised-cosine attack + cosine/exponential decay envelope guaranteed to start and end at 0.
fn soft_envelope(t: f32, attack_frac: f32) -> f32 {
    let attack = if t < attack_frac {
        0.5 * (1.0 - (PI * t / attack_frac).cos())
    } else {
        1.0
    };
    let release = 0.5 * (1.0 + (PI * t).cos());
    let decay = (-2.6 * t).exp();
    attack * release * (0.45 + 0.55 * decay)
}

fn synthesize_glide(
    duration_ms: u32,
    start_hz: f32,
    end_hz: f32,
    gain: f32,
    harmonic2: f32,
) -> Vec<i16> {
    let count = ((u64::from(SAMPLE_RATE_HZ) * u64::from(duration_ms)) / 1000) as usize;
    let mut out = Vec::with_capacity(count);
    let mut phase = 0.0f32;
    let denom = (count.saturating_sub(1)).max(1) as f32;

    for i in 0..count {
        let t = i as f32 / denom;
        let smooth_t = t * t * (3.0 - 2.0 * t);
        let freq = start_hz + (end_hz - start_hz) * smooth_t;
        phase += 2.0 * PI * freq / SAMPLE_RATE_HZ as f32;

        let env = soft_envelope(t, 0.14);
        let wave = phase.sin() + harmonic2 * (2.0 * phase).sin();
        let sample = (wave * env * gain).clamp(-0.95, 0.95);
        out.push((sample * f32::from(i16::MAX)) as i16);
    }
    out
}

fn synthesize_two_note(
    duration_ms: u32,
    first_hz: f32,
    second_hz: f32,
    gain: f32,
    harmonic2: f32,
) -> Vec<i16> {
    let count = ((u64::from(SAMPLE_RATE_HZ) * u64::from(duration_ms)) / 1000) as usize;
    let split = (count * 44) / 100;
    let mut out = Vec::with_capacity(count);
    let mut phase1 = 0.0f32;
    let mut phase2 = 0.0f32;

    for i in 0..count {
        let env = if i < split {
            let local_t = i as f32 / split.max(1) as f32;
            soft_envelope(local_t, 0.18) * 0.85
        } else {
            let rem = (count - split).max(1);
            let local_t = (i - split) as f32 / rem.saturating_sub(1).max(1) as f32;
            soft_envelope(local_t, 0.15)
        };
        let freq = if i < split { first_hz } else { second_hz };
        phase1 += 2.0 * PI * freq / SAMPLE_RATE_HZ as f32;
        phase2 += 2.0 * PI * (freq * 2.0) / SAMPLE_RATE_HZ as f32;

        let wave = phase1.sin() + harmonic2 * phase2.sin();
        let sample = (wave * env * gain).clamp(-0.95, 0.95);
        out.push((sample * f32::from(i16::MAX)) as i16);
    }
    out
}

fn synthesize_double_bump(duration_ms: u32, first_hz: f32, second_hz: f32, gain: f32) -> Vec<i16> {
    let count = ((u64::from(SAMPLE_RATE_HZ) * u64::from(duration_ms)) / 1000) as usize;
    let half = count / 2;
    let mut out = Vec::with_capacity(count);
    let mut phase = 0.0f32;

    for i in 0..count {
        let (local_t, freq) = if i < half {
            (i as f32 / half.saturating_sub(1).max(1) as f32, first_hz)
        } else {
            let rem = (count - half).saturating_sub(1).max(1);
            ((i - half) as f32 / rem as f32, second_hz)
        };
        phase += 2.0 * PI * freq / SAMPLE_RATE_HZ as f32;
        let env = soft_envelope(local_t, 0.18);
        let wave = phase.sin() + 0.20 * (2.0 * phase).sin();
        let sample = (wave * env * gain).clamp(-0.95, 0.95);
        out.push((sample * f32::from(i16::MAX)) as i16);
    }
    out
}

fn encode_pcm16_mono_wav(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate * 2;
    let block_align: u16 = 2;
    let bits_per_sample: u16 = 16;

    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk length
    wav.extend_from_slice(&1u16.to_le_bytes()); // AudioFormat = PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // NumChannels = 1 (mono)
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits_per_sample.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for &sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_CUES: [SoundCue; 5] = [
        SoundCue::Start,
        SoundCue::Stop,
        SoundCue::Cancel,
        SoundCue::Done,
        SoundCue::Error,
    ];

    #[test]
    fn builds_valid_short_pcm16_riff_wav_for_all_cues() {
        for cue in ALL_CUES {
            let wav = build_cue_wav(cue);
            assert!(
                wav.len() > 44 && wav.len() < 15_000,
                "{cue:?} wav size {} out of expected bounds",
                wav.len()
            );
            assert_eq!(&wav[0..4], b"RIFF", "{cue:?} missing RIFF header");
            assert_eq!(&wav[8..12], b"WAVE", "{cue:?} missing WAVE header");
            assert_eq!(&wav[12..16], b"fmt ", "{cue:?} missing fmt chunk");
            assert_eq!(&wav[36..40], b"data", "{cue:?} missing data chunk");

            let riff_chunk_size = u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize;
            assert_eq!(riff_chunk_size + 8, wav.len(), "{cue:?} RIFF size mismatch");

            let audio_format = u16::from_le_bytes(wav[20..22].try_into().unwrap());
            let channels = u16::from_le_bytes(wav[22..24].try_into().unwrap());
            let sample_rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
            let bits_per_sample = u16::from_le_bytes(wav[34..36].try_into().unwrap());
            let data_size = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;

            assert_eq!(audio_format, 1, "{cue:?} must be PCM");
            assert_eq!(channels, 1, "{cue:?} must be mono");
            assert!(sample_rate >= 16_000, "{cue:?} sample rate too low");
            assert_eq!(bits_per_sample, 16, "{cue:?} must be 16-bit PCM");
            assert_eq!(data_size + 44, wav.len(), "{cue:?} data size mismatch");

            let num_samples = data_size / 2;
            let duration_ms = (num_samples as f64 / f64::from(sample_rate)) * 1000.0;
            assert!(
                (25.0..=85.0).contains(&duration_ms),
                "{cue:?} duration {duration_ms:.1} ms outside 25..=85 ms"
            );

            // Verify non-silent audio AND smooth zero-click start/end envelope.
            let samples: Vec<i16> = wav[44..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c))
                .collect();
            let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(peak > 500, "{cue:?} peak amplitude {peak} is too quiet");
            assert!(peak < 24_000, "{cue:?} peak amplitude {peak} is too loud");
            assert!(
                samples[0].unsigned_abs() < 64,
                "{cue:?} first sample should start near zero"
            );
            assert!(
                samples[samples.len() - 1].unsigned_abs() < 64,
                "{cue:?} last sample should fade near zero"
            );
        }
    }

    #[test]
    fn distinct_cues_produce_distinct_waveforms() {
        let start = build_cue_wav(SoundCue::Start);
        let stop = build_cue_wav(SoundCue::Stop);
        let cancel = build_cue_wav(SoundCue::Cancel);
        let done = build_cue_wav(SoundCue::Done);
        let error = build_cue_wav(SoundCue::Error);

        assert_ne!(start, stop);
        assert_ne!(start, cancel);
        assert_ne!(start, done);
        assert_ne!(start, error);
        assert_ne!(done, error);
    }

    #[test]
    fn play_cue_disabled_is_noop() {
        for cue in ALL_CUES {
            play_cue(cue, false);
        }
    }
}
