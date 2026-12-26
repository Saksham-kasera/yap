//! Offline local speech-to-text catalog, resumable SHA-256 model downloader,
//! framed RAM-only stdin/stdout IPC protocol, and `LocalTranscriber` client.
//!
//! Architecture & memory invariant:
//! - `yap.exe` links only this lightweight library (ZERO ONNX Runtime linked in).
//! - Heavy inference runs inside the isolated `yap-local-stt.exe` helper process,
//!   spawned lazily on demand and exited automatically after 5 idle minutes so
//!   Windows reclaims 100% of ONNX RAM immediately.
//! - Audio is streamed strictly over pipe in RAM (never written to disk).

pub mod catalog;
pub mod client;
pub mod download;
pub mod protocol;

pub use catalog::{
    default_models_dir, find_model_spec, is_model_installed, locate_model_files, model_catalog,
    model_install_dir, LocalModelFiles, LocalModelKind, LocalModelSpec, LocalModelStatus,
};
pub use client::{resolve_worker_exe_path, LocalTranscriber, LocalTranscriberConfig};
pub use download::{delete_model, download_and_install_model, DownloadPhase, DownloadProgress};
pub use protocol::{
    pcm16_to_le_bytes, read_frame, write_frame, WorkerRequest, WorkerResponse, MAX_FRAME_BYTES,
};
