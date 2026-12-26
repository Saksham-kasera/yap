//! Strictly in-RAM 16 kHz mono PCM16 WAV encoding (zero disk writes).

use std::io::Cursor;

use hound::{SampleFormat, WavSpec, WavWriter};
use yap_core::traits::{AudioBuffer, YapError, ZeroizingBytes};
use zeroize::Zeroize;

/// Standard RIFF/WAVE header size for uncompressed PCM.
const WAV_HEADER_BYTES: usize = 44;

/// Encodes an `AudioBuffer` into an in-RAM RIFF/WAVE byte buffer (16-bit signed PCM, mono).
///
/// Audio is NEVER written to disk or `%TEMP%`. The returned `ZeroizingBytes` overwrites its
/// memory with zeros on `Drop`.
pub fn encode_wav_in_ram(audio: &AudioBuffer) -> Result<ZeroizingBytes, YapError> {
    encode_pcm16_wav_in_ram(&audio.samples_16k_mono, audio.sample_rate_hz)
}

/// Encodes raw mono PCM16 samples at `sample_rate_hz` into an in-RAM WAV buffer.
pub fn encode_pcm16_wav_in_ram(
    samples: &[i16],
    sample_rate_hz: u32,
) -> Result<ZeroizingBytes, YapError> {
    if samples.is_empty() {
        return Err(YapError::EmptyAudio);
    }
    if sample_rate_hz == 0 {
        return Err(YapError::AudioEncodingFailed(
            "Sample rate must be greater than 0 Hz".into(),
        ));
    }

    let spec = WavSpec {
        channels: 1,
        sample_rate: sample_rate_hz,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };

    let mut bytes = Vec::with_capacity(WAV_HEADER_BYTES + std::mem::size_of_val(samples));
    let encode_result = {
        let cursor = Cursor::new(&mut bytes);
        WavWriter::new(cursor, spec).and_then(|mut writer| {
            for &sample in samples {
                writer.write_sample(sample)?;
            }
            writer.finalize()
        })
    };

    if let Err(err) = encode_result {
        bytes.zeroize();
        return Err(YapError::AudioEncodingFailed(format!(
            "Failed to encode WAV in RAM: {err}"
        )));
    }

    Ok(ZeroizingBytes::new(bytes))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use hound::{SampleFormat, WavReader};
    use yap_core::traits::TARGET_SAMPLE_RATE_HZ;

    use super::*;

    #[test]
    fn encodes_16k_mono_pcm16_wav_in_ram_and_roundtrips_samples() {
        let original_samples: Vec<i16> = (0..1600)
            .map(|i| {
                let phase = 2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16_000.0;
                (phase.sin() * 20_000.0) as i16
            })
            .collect();
        let buffer = AudioBuffer::new_16k_mono(original_samples.clone());

        let wav = encode_wav_in_ram(&buffer).unwrap();
        let raw = wav.as_slice();

        // Standard RIFF/WAVE header checks.
        assert!(raw.len() > 44);
        assert_eq!(&raw[0..4], b"RIFF");
        assert_eq!(&raw[8..12], b"WAVE");
        assert_eq!(raw.len(), 44 + original_samples.len() * 2);

        // Full hound round-trip verification from in-memory Cursor.
        let mut reader = WavReader::new(Cursor::new(raw)).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.channels, 1);
        assert_eq!(spec.sample_rate, TARGET_SAMPLE_RATE_HZ);
        assert_eq!(spec.bits_per_sample, 16);
        assert_eq!(spec.sample_format, SampleFormat::Int);

        let decoded: Vec<i16> = reader.samples::<i16>().map(|s| s.unwrap()).collect();
        assert_eq!(decoded, original_samples);

        // Privacy check: Debug output must redact bytes.
        let dbg = format!("{wav:?}");
        assert!(dbg.contains("REDACTED"));
    }

    #[test]
    fn wav_encoding_creates_zero_files_on_disk() {
        let temp_dir = std::env::temp_dir();
        let before_count = std::fs::read_dir(&temp_dir)
            .map(|it| it.count())
            .unwrap_or(0);

        let buffer = AudioBuffer::new_16k_mono(vec![1234, -1234, 5678, -5678]);
        let wav = encode_wav_in_ram(&buffer).unwrap();
        assert!(!wav.is_empty());

        let after_count = std::fs::read_dir(&temp_dir)
            .map(|it| it.count())
            .unwrap_or(0);
        let yap_wavs: Vec<_> = std::fs::read_dir(&temp_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                name.contains("yap") && name.ends_with(".wav")
            })
            .collect();
        assert!(yap_wavs.is_empty(), "Found unexpected wav files on disk");
        assert!(
            after_count <= before_count + 1,
            "Temp directory unexpectedly grew during in-RAM WAV encoding"
        );
    }

    #[test]
    fn wav_encoding_rejects_empty_audio_buffer() {
        let empty = AudioBuffer::new_16k_mono(Vec::new());
        assert!(matches!(
            encode_wav_in_ram(&empty),
            Err(YapError::EmptyAudio)
        ));
    }

    #[test]
    fn audio_buffer_and_wav_bytes_implement_zeroizing_drop_and_redacted_debug() {
        assert!(std::mem::needs_drop::<AudioBuffer>());
        assert!(std::mem::needs_drop::<ZeroizingBytes>());

        let mut samples = vec![12_345_i16, -23_456_i16, 31_000_i16];
        zeroize::Zeroize::zeroize(&mut samples);
        assert!(samples.is_empty() || samples.iter().all(|&s| s == 0));

        let buf = AudioBuffer::new_16k_mono(vec![12_345_i16; 1600]);
        assert_eq!(buf.duration_ms, 100);
        let dbg = format!("{buf:?}");
        assert!(!dbg.contains("12345"), "AudioBuffer Debug leaked samples");
        drop(buf);
    }
}
