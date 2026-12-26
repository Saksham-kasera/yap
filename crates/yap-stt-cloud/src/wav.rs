//! Strictly in-RAM PCM16 WAV encoding (never touches disk or `%TEMP%`).

use yap_core::traits::{AudioBuffer, YapError, ZeroizingBytes};

/// Encodes an in-RAM `AudioBuffer` (mono PCM16) into a valid RIFF/WAVE byte buffer in RAM.
///
/// The returned `ZeroizingBytes` automatically zeroes its backing memory on `Drop`.
pub fn encode_pcm16_wav_in_ram(audio: &AudioBuffer) -> Result<ZeroizingBytes, YapError> {
    if audio.is_empty() {
        return Err(YapError::EmptyAudio);
    }
    if audio.sample_rate_hz == 0 {
        return Err(YapError::AudioEncodingFailed(
            "Sample rate must be greater than zero".into(),
        ));
    }

    let num_channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let bytes_per_sample: u16 = bits_per_sample / 8;
    let block_align: u16 = num_channels * bytes_per_sample;
    let byte_rate: u32 = audio
        .sample_rate_hz
        .checked_mul(u32::from(block_align))
        .ok_or_else(|| YapError::AudioEncodingFailed("WAV byte rate overflow".into()))?;

    let data_bytes_len: usize = audio
        .samples_16k_mono
        .len()
        .checked_mul(usize::from(bytes_per_sample))
        .ok_or_else(|| YapError::AudioEncodingFailed("WAV data length overflow".into()))?;
    let data_chunk_size = u32::try_from(data_bytes_len)
        .map_err(|_| YapError::AudioEncodingFailed("WAV audio exceeds 4 GiB RIFF limit".into()))?;
    let riff_chunk_size = 36_u32
        .checked_add(data_chunk_size)
        .ok_or_else(|| YapError::AudioEncodingFailed("WAV RIFF header size overflow".into()))?;

    let mut out = Vec::with_capacity(44 + data_bytes_len);

    // RIFF header
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_chunk_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");

    // fmt sub-chunk (PCM = 1)
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&num_channels.to_le_bytes());
    out.extend_from_slice(&audio.sample_rate_hz.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());

    // data sub-chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_chunk_size.to_le_bytes());
    for &sample in &audio.samples_16k_mono {
        out.extend_from_slice(&sample.to_le_bytes());
    }

    Ok(ZeroizingBytes::new(out))
}
