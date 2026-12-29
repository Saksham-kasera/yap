//! `LocalTranscriber` IPC client managing the lazy-spawned `yap-local-stt.exe` worker.
//!
//! Zero ONNX Runtime code is linked into `yap.exe`. Audio is streamed strictly over
//! stdin pipe in RAM and the worker exits automatically after `idle_timeout_secs` (default 300 s).

use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use yap_core::traits::{
    AudioBuffer, Transcriber, TranscriberKind, TranscriptionRequest, TranscriptionResult, YapError,
};

use crate::catalog::LocalModelKind;
use crate::protocol::{
    pcm16_to_le_bytes, read_frame, write_frame, zeroize_pcm_bytes, WorkerRequest, WorkerResponse,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Configuration for spawning `yap-local-stt.exe`.
#[derive(Debug, Clone)]
pub struct LocalTranscriberConfig {
    pub worker_exe: PathBuf,
    pub model_dir: PathBuf,
    pub model_id: Option<String>,
    pub model_kind: LocalModelKind,
    pub idle_timeout_secs: u64,
    pub selftest: bool,
}

impl LocalTranscriberConfig {
    #[must_use]
    pub fn new(
        worker_exe: PathBuf,
        model_dir: PathBuf,
        model_kind: LocalModelKind,
        idle_timeout_secs: u64,
    ) -> Self {
        Self {
            worker_exe,
            model_dir,
            model_id: None,
            model_kind,
            idle_timeout_secs: idle_timeout_secs.max(1),
            selftest: false,
        }
    }

    #[must_use]
    pub fn with_model_id(mut self, model_id: impl Into<String>) -> Self {
        let trimmed = model_id.into().trim().to_owned();
        self.model_id = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        self
    }

    #[must_use]
    pub fn with_selftest(mut self, selftest: bool) -> Self {
        self.selftest = selftest;
        self
    }
}

/// Resolves `yap-local-stt` relative to a running executable path.
///
/// Checks sibling placement first (`Contents/MacOS/yap-local-stt` or next to `yap.exe`),
/// then on macOS falls back to the standard `.app` bundle `../Resources/yap-local-stt`.
#[must_use]
pub fn resolve_worker_exe_from_current_exe(current_exe: &Path, is_macos: bool) -> PathBuf {
    let name = if cfg!(windows) && !is_macos {
        "yap-local-stt.exe"
    } else {
        "yap-local-stt"
    };
    if let Some(dir) = current_exe.parent() {
        let sibling = dir.join(name);
        if sibling.is_file() || !is_macos {
            return sibling;
        }
        if let Some(contents_dir) = dir.parent() {
            let bundled = contents_dir.join("Resources").join(name);
            if bundled.is_file() {
                return bundled;
            }
        }
        return sibling;
    }
    PathBuf::from(name)
}

/// Resolves `yap-local-stt` next to the running `yap` executable (or inside `Contents/Resources/`
/// on macOS `.app` bundles).
#[must_use]
pub fn resolve_worker_exe_path() -> PathBuf {
    let name = if cfg!(windows) {
        "yap-local-stt.exe"
    } else {
        "yap-local-stt"
    };
    std::env::current_exe()
        .map(|exe| resolve_worker_exe_from_current_exe(&exe, cfg!(target_os = "macos")))
        .unwrap_or_else(|_| PathBuf::from(name))
}

struct WorkerHandle {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl WorkerHandle {
    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn send_json_and_wait(
        &mut self,
        req: &WorkerRequest,
        pcm: Option<&[u8]>,
    ) -> Result<WorkerResponse, YapError> {
        let req_bytes = serde_json::to_vec(req)
            .map_err(|e| YapError::InvalidResponse(format!("IPC encode error: {e}")))?;
        write_frame(&mut self.stdin, &req_bytes)
            .map_err(|e| YapError::AudioCaptureFailed(format!("Local worker send failed: {e}")))?;
        if let Some(bytes) = pcm {
            write_frame(&mut self.stdin, bytes).map_err(|e| {
                YapError::AudioCaptureFailed(format!("Local worker PCM send failed: {e}"))
            })?;
        }
        let resp_bytes = read_frame(&mut self.stdout)
            .map_err(|e| YapError::InvalidResponse(format!("Local worker read failed: {e}")))?
            .ok_or_else(|| YapError::InvalidResponse("Local worker exited unexpectedly".into()))?;
        serde_json::from_slice::<WorkerResponse>(&resp_bytes)
            .map_err(|e| YapError::InvalidResponse(format!("Local worker decode failed: {e}")))
    }

    fn shutdown(&mut self) {
        if self.is_alive() {
            if let Ok(encoded) = serde_json::to_vec(&WorkerRequest::Shutdown) {
                let _ = write_frame(&mut self.stdin, &encoded);
            }
            let _ = self.child.wait();
        }
    }
}

/// Lazy-spawning local offline `Transcriber` backed by `yap-local-stt.exe`.
pub struct LocalTranscriber {
    config: LocalTranscriberConfig,
    worker: Arc<Mutex<Option<WorkerHandle>>>,
}

impl std::fmt::Debug for LocalTranscriber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalTranscriber")
            .field("model_kind", &self.config.model_kind)
            .field("idle_timeout_secs", &self.config.idle_timeout_secs)
            .field("selftest", &self.config.selftest)
            .finish()
    }
}

impl LocalTranscriber {
    #[must_use]
    pub fn new(config: LocalTranscriberConfig) -> Self {
        Self {
            config,
            worker: Arc::new(Mutex::new(None)),
        }
    }

    #[must_use]
    pub fn model_dir(&self) -> &Path {
        &self.config.model_dir
    }

    /// Returns `true` if `yap-local-stt.exe` is currently alive in memory.
    pub fn is_worker_running(&self) -> bool {
        let Ok(mut guard) = self.worker.lock() else {
            return false;
        };
        if let Some(handle) = guard.as_mut() {
            if handle.is_alive() {
                return true;
            }
            *guard = None;
        }
        false
    }

    /// Sends a lightweight `Ping` (spawning the worker lazily if not running).
    pub fn ping(&self) -> Result<WorkerResponse, YapError> {
        let mut guard = self
            .worker
            .lock()
            .map_err(|_| YapError::AudioCaptureFailed("Local worker lock poisoned".into()))?;
        self.ensure_worker_locked(&mut guard)?;
        let handle = guard.as_mut().expect("worker spawned");
        handle.send_json_and_wait(&WorkerRequest::Ping, None)
    }

    /// Gracefully stops the worker child process if running so Windows reclaims 100% RAM.
    pub fn shutdown_worker(&self) {
        if let Ok(mut guard) = self.worker.lock() {
            if let Some(mut handle) = guard.take() {
                handle.shutdown();
            }
        }
    }

    /// Drops the stored child handle & pipe buffers if the worker has already exited.
    ///
    /// Returns `true` when no worker process is running after the check.
    pub fn reap_if_exited(&self) -> bool {
        let Ok(mut guard) = self.worker.lock() else {
            return false;
        };
        if let Some(handle) = guard.as_mut() {
            if handle.is_alive() {
                return false;
            }
            *guard = None;
        }
        true
    }

    fn ensure_worker_locked(&self, slot: &mut Option<WorkerHandle>) -> Result<(), YapError> {
        ensure_worker_locked_with_config(&self.config, slot)
    }
}

fn ensure_worker_locked_with_config(
    config: &LocalTranscriberConfig,
    slot: &mut Option<WorkerHandle>,
) -> Result<(), YapError> {
    if let Some(handle) = slot.as_mut() {
        if handle.is_alive() {
            return Ok(());
        }
        *slot = None;
    }

    if !config.worker_exe.is_file() {
        return Err(YapError::Unsupported(
            "Local speech helper (yap-local-stt.exe) is not installed next to Yap".into(),
        ));
    }

    let mut cmd = Command::new(&config.worker_exe);
    cmd.arg("--model-dir")
        .arg(&config.model_dir)
        .arg("--model-kind")
        .arg(config.model_kind.as_cli_str())
        .arg("--idle-timeout-secs")
        .arg(config.idle_timeout_secs.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    if let Some(model_id) = config.model_id.as_deref() {
        cmd.arg("--model-id").arg(model_id);
    }

    if config.selftest {
        cmd.arg("--selftest");
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| YapError::Unsupported(format!("Failed to start local STT worker: {e}")))?;

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| YapError::Unsupported("Failed to open worker stdin pipe".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| YapError::Unsupported("Failed to open worker stdout pipe".into()))?;

    *slot = Some(WorkerHandle {
        child,
        stdin: BufWriter::new(stdin),
        stdout: BufReader::new(stdout),
    });
    Ok(())
}

impl Drop for LocalTranscriber {
    fn drop(&mut self) {
        self.shutdown_worker();
    }
}

#[async_trait]
impl Transcriber for LocalTranscriber {
    fn kind(&self) -> TranscriberKind {
        TranscriberKind::Local
    }

    async fn transcribe(
        &self,
        audio: &AudioBuffer,
        request: &TranscriptionRequest,
    ) -> Result<TranscriptionResult, YapError> {
        if audio.is_empty() {
            return Err(YapError::EmptyAudio);
        }

        let started = Instant::now();
        let mut pcm_bytes = pcm16_to_le_bytes(&audio.samples_16k_mono);
        let sample_rate_hz = audio.sample_rate_hz;
        let language_hint = request.language_hint.clone();

        let config = self.config.clone();
        let worker_arc = Arc::clone(&self.worker);
        let worker_resp = tokio::task::spawn_blocking(move || {
            let mut guard = worker_arc
                .lock()
                .map_err(|_| YapError::AudioCaptureFailed("Local worker lock poisoned".into()))?;
            ensure_worker_locked_with_config(&config, &mut guard)?;
            let handle = guard.as_mut().expect("worker spawned");
            let req = WorkerRequest::Transcribe {
                sample_rate_hz,
                language_hint,
                pcm_byte_len: pcm_bytes.len(),
            };
            let res = handle.send_json_and_wait(&req, Some(&pcm_bytes));
            zeroize_pcm_bytes(&mut pcm_bytes);
            res
        })
        .await
        .map_err(|e| YapError::AudioCaptureFailed(format!("Local worker join error: {e}")))?;

        let resp = worker_resp?;
        if !resp.ok {
            return Err(YapError::InvalidResponse(
                resp.error
                    .unwrap_or_else(|| "Local transcription failed".into()),
            ));
        }

        Ok(TranscriptionResult {
            text: resp.text,
            detected_language: request.language_hint.clone(),
            latency_ms: started.elapsed().as_millis() as u64,
            filtered_as_hallucination: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_macos_app_bundle_worker_path() {
        let base =
            std::env::temp_dir().join(format!("yap_worker_bundle_test_{}", std::process::id()));
        let macos_dir = base.join("Yap.app").join("Contents").join("MacOS");
        let resources_dir = base.join("Yap.app").join("Contents").join("Resources");
        let _ = std::fs::create_dir_all(&macos_dir);
        let _ = std::fs::create_dir_all(&resources_dir);
        let fake_exe = macos_dir.join("yap");
        let bundled_worker = resources_dir.join("yap-local-stt");
        std::fs::write(&bundled_worker, b"").unwrap();

        let resolved = resolve_worker_exe_from_current_exe(&fake_exe, true);
        assert_eq!(resolved, bundled_worker);

        let sibling_worker = macos_dir.join("yap-local-stt");
        std::fs::write(&sibling_worker, b"").unwrap();
        let preferred = resolve_worker_exe_from_current_exe(&fake_exe, true);
        assert_eq!(preferred, sibling_worker);

        let _ = std::fs::remove_dir_all(&base);
    }
}
