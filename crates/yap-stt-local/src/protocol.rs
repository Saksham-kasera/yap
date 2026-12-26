//! Length-prefixed binary IPC protocol between `yap.exe` and `yap-local-stt.exe`.
//!
//! Privacy invariants:
//! - Audio PCM16 samples travel strictly over stdin pipe in RAM (zero temp files).
//! - `Debug` implementations redact transcript text and raw PCM bytes.

use std::fmt;
use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// Hard frame cap (64 MiB — > 33 minutes of 16 kHz mono PCM16).
pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Control request sent from `yap.exe` to `yap-local-stt.exe`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkerRequest {
    Ping,
    Transcribe {
        sample_rate_hz: u32,
        language_hint: Option<String>,
        pcm_byte_len: usize,
    },
    Shutdown,
}

impl fmt::Debug for WorkerRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ping => f.write_str("WorkerRequest::Ping"),
            Self::Transcribe {
                sample_rate_hz,
                language_hint,
                pcm_byte_len,
            } => f
                .debug_struct("WorkerRequest::Transcribe")
                .field("sample_rate_hz", sample_rate_hz)
                .field("language_hint", language_hint)
                .field("pcm_byte_len", pcm_byte_len)
                .finish(),
            Self::Shutdown => f.write_str("WorkerRequest::Shutdown"),
        }
    }
}

/// Response returned from `yap-local-stt.exe` to `yap.exe`.
///
/// `Debug` redacts `text` so transcripts never enter logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerResponse {
    pub ok: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub selftest: bool,
}

impl fmt::Debug for WorkerResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkerResponse")
            .field("ok", &self.ok)
            .field("text_len", &self.text.len())
            .field("error", &self.error)
            .field("selftest", &self.selftest)
            .finish()
    }
}

/// Writes a 4-byte little-endian length prefix followed by `payload`.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPC frame exceeds maximum allowed size",
        ));
    }
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "IPC frame length overflow"))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Reads a 4-byte little-endian length-prefixed frame, returning `Ok(None)` on clean EOF.
pub fn read_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Incoming IPC frame exceeds maximum allowed size",
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(Some(buf))
}

/// Converts PCM16 mono samples to little-endian bytes for pipe streaming.
#[must_use]
pub fn pcm16_to_le_bytes(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// Converts little-endian PCM16 bytes back into normalized `f32` samples in `[-1.0, 1.0]`.
pub fn le_bytes_to_f32(bytes: &[u8]) -> io::Result<Vec<f32>> {
    if !bytes.len().is_multiple_of(2) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PCM16 byte buffer must have even length",
        ));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let (pairs, _) = bytes.as_chunks::<2>();
    for &pair in pairs {
        let sample = i16::from_le_bytes(pair);
        out.push(f32::from(sample) / 32768.0);
    }
    Ok(out)
}

/// Zeroizes a temporary PCM byte buffer in place before dropping.
pub fn zeroize_pcm_bytes(buf: &mut [u8]) {
    buf.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frame_roundtrip_and_eof() {
        let req = WorkerRequest::Transcribe {
            sample_rate_hz: 16_000,
            language_hint: Some("hi".into()),
            pcm_byte_len: 640,
        };
        let encoded = serde_json::to_vec(&req).unwrap();
        let mut wire = Vec::new();
        write_frame(&mut wire, &encoded).unwrap();

        let mut cursor = Cursor::new(wire);
        let decoded_bytes = read_frame(&mut cursor).unwrap().expect("frame");
        let decoded: WorkerRequest = serde_json::from_slice(&decoded_bytes).unwrap();
        assert_eq!(decoded, req);
        assert!(read_frame(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn debug_redacts_transcript_and_pcm_converts_accurately() {
        let resp = WorkerResponse {
            ok: true,
            text: "secret dictated line".into(),
            error: None,
            selftest: false,
        };
        let dbg = format!("{resp:?}");
        assert!(!dbg.contains("secret dictated line"));
        assert!(dbg.contains("text_len: 20"));

        let samples = vec![0i16, 16384, -32768];
        let bytes = pcm16_to_le_bytes(&samples);
        let floats = le_bytes_to_f32(&bytes).unwrap();
        assert!((floats[0] - 0.0).abs() < 1e-6);
        assert!((floats[1] - 0.5).abs() < 1e-4);
        assert!((floats[2] - (-1.0)).abs() < 1e-6);
    }
}
