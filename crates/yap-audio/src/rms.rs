//! RMS amplitude calculation and channel downmixing helpers.

/// Computes normalized root-mean-square amplitude in `[0.0, 1.0]` for floating-point PCM samples.
///
/// Non-finite samples (`NaN`, `+/-inf`) are treated as `0.0` so malformed audio never produces
/// `NaN` waveform bars.
#[must_use]
pub fn calculate_rms_f32(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let mut sum_sq = 0.0_f64;
    for &sample in samples {
        if sample.is_finite() {
            let s = f64::from(sample);
            sum_sq += s * s;
        }
    }

    let rms = (sum_sq / (samples.len() as f64)).sqrt();
    if rms.is_finite() {
        (rms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Computes normalized root-mean-square amplitude in `[0.0, 1.0]` for signed 16-bit PCM samples.
#[must_use]
pub fn calculate_rms_i16(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let mut sum_sq = 0.0_f64;
    for &sample in samples {
        let normalized = f64::from(sample) / 32_768.0_f64;
        sum_sq += normalized * normalized;
    }

    let rms = (sum_sq / (samples.len() as f64)).sqrt();
    if rms.is_finite() {
        (rms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Downmixes interleaved multi-channel `f32` audio into mono `f32` samples appended to `out`.
pub fn downmix_to_mono_f32(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels == 0 || interleaved.is_empty() {
        return;
    }

    if channels == 1 {
        out.reserve(interleaved.len());
        for &sample in interleaved {
            out.push(if sample.is_finite() { sample } else { 0.0 });
        }
        return;
    }

    let frames = interleaved.len() / channels;
    out.reserve(frames);
    let inv_channels = 1.0_f64 / (channels as f64);

    for frame in interleaved.chunks_exact(channels) {
        let mut acc = 0.0_f64;
        for &sample in frame {
            if sample.is_finite() {
                acc += f64::from(sample);
            }
        }
        out.push((acc * inv_channels) as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_of_empty_and_silence_is_zero() {
        assert_eq!(calculate_rms_f32(&[]), 0.0);
        assert_eq!(calculate_rms_f32(&[0.0; 512]), 0.0);
        assert_eq!(calculate_rms_i16(&[]), 0.0);
        assert_eq!(calculate_rms_i16(&[0; 512]), 0.0);
    }

    #[test]
    fn rms_of_full_scale_signal_is_approximately_one() {
        let pos = vec![1.0_f32; 256];
        let neg = vec![-1.0_f32; 256];
        assert!((calculate_rms_f32(&pos) - 1.0).abs() < 1e-5);
        assert!((calculate_rms_f32(&neg) - 1.0).abs() < 1e-5);

        let pos_i16 = vec![i16::MAX; 256];
        let neg_i16 = vec![i16::MIN; 256];
        assert!((calculate_rms_i16(&pos_i16) - 1.0).abs() < 1e-3);
        assert!((calculate_rms_i16(&neg_i16) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn rms_of_full_scale_sine_wave_matches_inv_sqrt_2() {
        let samples: Vec<f32> = (0..1600)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin())
            .collect();
        let rms = calculate_rms_f32(&samples);
        let expected = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (rms - expected).abs() < 0.01,
            "expected ~{expected}, got {rms}"
        );
    }

    #[test]
    fn rms_sanitizes_non_finite_and_clamps_out_of_range() {
        assert_eq!(
            calculate_rms_f32(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY]),
            0.0
        );
        assert_eq!(calculate_rms_f32(&[5.0, -5.0]), 1.0);
    }

    #[test]
    fn downmix_stereo_to_mono_averages_channels() {
        let interleaved = [1.0_f32, 0.0, 0.5, -0.5, -1.0, -1.0];
        let mut mono = Vec::new();
        downmix_to_mono_f32(&interleaved, 2, &mut mono);
        assert_eq!(mono, vec![0.5, 0.0, -1.0]);

        let mut passthrough = Vec::new();
        downmix_to_mono_f32(&[0.25, -0.25], 1, &mut passthrough);
        assert_eq!(passthrough, vec![0.25, -0.25]);
    }
}
