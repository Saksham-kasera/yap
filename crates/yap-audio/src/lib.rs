//! WASAPI audio capture, high-quality resampling to 16 kHz mono PCM16, and strictly in-RAM WAV
//! encoding for Yap.
//!
//! Privacy invariants:
//! - Recorded audio is kept strictly in RAM and zeroized on `Drop`.
//! - No `.wav` or `.pcm` file is ever written to disk or `%TEMP%`.
//! - No audio samples are ever logged.

pub mod capture;
pub mod resample;
pub mod rms;
pub mod wav;

pub use capture::{
    classify_cpal_error, is_non_fatal_stream_error, list_input_devices, start_recording,
    ActiveRecording, AudioDeviceInfo, AudioRecorder, CaptureConfig, CaptureOutput,
    CaptureReadinessTracker, CaptureTiming,
};
pub use resample::{f32_to_i16, resample_to_16k_mono_i16, MonoResampler};
pub use rms::{calculate_rms_f32, calculate_rms_i16, downmix_to_mono_f32};
pub use wav::{encode_pcm16_wav_in_ram, encode_wav_in_ram};
pub use yap_core::traits::{AudioBuffer, ZeroizingBytes, TARGET_SAMPLE_RATE_HZ};
