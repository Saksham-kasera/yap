//! End-to-end lifecycle test for `LocalTranscriber` + `yap-local-stt` helper process:
//! lazy spawn -> IPC ping -> RAM-only transcribe -> automatic idle unload.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use yap_core::config::LanguageMode;
use yap_core::traits::{AudioBuffer, Transcriber, TranscriptionRequest};
use yap_stt_local::catalog::LocalModelKind;
use yap_stt_local::client::{LocalTranscriber, LocalTranscriberConfig};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_spawns_lazily_handles_ipc_and_unloads_after_idle_timeout() {
    let worker_exe = PathBuf::from(env!("CARGO_BIN_EXE_yap-local-stt"));
    let transcriber = LocalTranscriber::new(
        LocalTranscriberConfig::new(
            worker_exe,
            std::env::temp_dir(),
            LocalModelKind::OfflineWhisper,
            2,
        )
        .with_selftest(true),
    );

    assert!(!transcriber.is_worker_running());

    let pong = transcriber.ping().expect("ping spawns worker");
    assert!(pong.ok && pong.selftest);
    assert!(transcriber.is_worker_running());

    let audio = AudioBuffer::new_16k_mono(vec![100i16; 1600]);
    let req = TranscriptionRequest {
        model: "selftest".into(),
        language: LanguageMode::Auto,
        language_hint: None,
        prompt_hint: None,
        timeout_ms: 5_000,
    };
    let result = transcriber
        .transcribe(&audio, &req)
        .await
        .expect("transcribe");
    assert_eq!(result.text, "selftest transcript");
    assert!(transcriber.is_worker_running());

    // Wait up to 5 s for the 2-second idle timeout to exit the worker automatically.
    let deadline = Instant::now() + Duration::from_secs(5);
    while transcriber.is_worker_running() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    assert!(
        !transcriber.is_worker_running(),
        "worker process should exit cleanly after idle timeout"
    );
}
