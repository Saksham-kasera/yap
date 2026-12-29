//! Isolated offline speech-to-text worker process (`yap-local-stt.exe`).
//!
//! Lifecycle:
//! - Spawned lazily by `yap.exe` on first offline dictation (0 MB RAM when idle).
//! - Streams 16 kHz mono PCM16 strictly over stdin/stdout pipes (zero temp files).
//! - Exits cleanly (`exit(0)`) after `--idle-timeout-secs` (default 300 s / 5 minutes)
//!   so Windows immediately reclaims 100% of ONNX Runtime RAM.

use std::io::{self, BufReader, BufWriter};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use yap_stt_local::catalog::LocalModelKind;
use yap_stt_local::protocol::{
    read_frame, write_frame, zeroize_pcm_bytes, WorkerRequest, WorkerResponse,
};

#[derive(Debug)]
struct CliArgs {
    #[cfg_attr(not(feature = "sherpa-runtime"), allow(dead_code))]
    model_dir: PathBuf,
    #[cfg_attr(not(feature = "sherpa-runtime"), allow(dead_code))]
    model_id: Option<String>,
    #[cfg_attr(not(feature = "sherpa-runtime"), allow(dead_code))]
    model_kind: LocalModelKind,
    idle_timeout_secs: u64,
    selftest: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut model_dir = None;
    let mut model_id = None;
    let mut model_kind = LocalModelKind::OfflineWhisper;
    let mut idle_timeout_secs = 300u64;
    let mut selftest = false;

    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--model-dir" => {
                let val = iter.next().ok_or("Missing value for --model-dir")?;
                model_dir = Some(PathBuf::from(val));
            }
            "--model-id" => {
                let val = iter.next().ok_or("Missing value for --model-id")?;
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    model_id = Some(trimmed.to_owned());
                }
            }
            "--model-kind" => {
                let val = iter.next().ok_or("Missing value for --model-kind")?;
                model_kind = LocalModelKind::parse_cli(&val)
                    .ok_or_else(|| format!("Invalid --model-kind '{val}'"))?;
            }
            "--idle-timeout-secs" => {
                let val = iter.next().ok_or("Missing value for --idle-timeout-secs")?;
                idle_timeout_secs = val
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid --idle-timeout-secs '{val}'"))?
                    .max(1);
            }
            "--selftest" => {
                selftest = true;
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
    }

    Ok(CliArgs {
        model_dir: model_dir.unwrap_or_default(),
        model_id,
        model_kind,
        idle_timeout_secs,
        selftest,
    })
}

fn trim_worker_memory() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetProcessHeap() -> isize;
            fn HeapCompact(h_heap: isize, dw_flags: u32) -> usize;
            fn GetCurrentProcess() -> isize;
            fn SetProcessWorkingSetSize(h_process: isize, dw_min: usize, dw_max: usize) -> i32;
        }

        // SAFETY: Standard Win32 self-process memory trim calls with no borrowed buffers.
        unsafe {
            let heap = GetProcessHeap();
            if heap != 0 {
                let _ = HeapCompact(heap, 0);
            }
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: Best-effort macOS libc heap relief across all malloc zones when `zone` is NULL.
        unsafe {
            let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
}

enum Incoming {
    Frame(Vec<u8>),
    Eof,
    Error(String),
}

#[cfg(feature = "sherpa-runtime")]
mod runtime {
    use std::path::Path;

    use sherpa_onnx::{
        OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig,
        OfflineWhisperModelConfig, OnlineRecognizer, OnlineRecognizerConfig,
        OnlineTransducerModelConfig,
    };
    use yap_stt_local::catalog::{
        find_model_spec, locate_model_files, model_catalog, LocalModelKind,
    };

    pub enum Engine {
        Offline(OfflineRecognizer),
        Online(OnlineRecognizer),
    }

    pub fn load_engine(
        model_dir: &Path,
        model_id: Option<&str>,
        kind: LocalModelKind,
    ) -> Result<Engine, String> {
        let mut resolved = model_id
            .and_then(find_model_spec)
            .filter(|s| s.kind == kind)
            .and_then(|s| locate_model_files(model_dir, s).ok());

        if resolved.is_none() {
            resolved = model_dir
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(find_model_spec)
                .filter(|s| s.kind == kind)
                .and_then(|s| locate_model_files(model_dir, s).ok());
        }

        if resolved.is_none() {
            for spec in model_catalog().iter().filter(|s| s.kind == kind) {
                if let Ok(files) = locate_model_files(model_dir, spec) {
                    resolved = Some(files);
                    break;
                }
            }
        }

        let files = resolved
            .ok_or_else(|| "Model files are incomplete or unsupported for this kind".to_owned())?;

        match kind {
            LocalModelKind::OfflineWhisper => {
                let mut cfg = OfflineRecognizerConfig::default();
                cfg.model_config.whisper = OfflineWhisperModelConfig {
                    encoder: Some(files.encoder.to_string_lossy().into_owned()),
                    decoder: Some(files.decoder.to_string_lossy().into_owned()),
                    language: Some(String::new()),
                    task: Some("transcribe".into()),
                    tail_paddings: -1,
                    ..Default::default()
                };
                cfg.model_config.tokens = Some(files.tokens.to_string_lossy().into_owned());
                cfg.model_config.num_threads = 2;
                cfg.decoding_method = Some("greedy_search".into());
                let rec = OfflineRecognizer::create(&cfg)
                    .ok_or_else(|| "Failed to initialize Whisper offline recognizer".to_owned())?;
                Ok(Engine::Offline(rec))
            }
            LocalModelKind::OfflineNemoTransducer => {
                let joiner = files
                    .joiner
                    .ok_or_else(|| "Missing joiner.int8.onnx".to_owned())?;
                let mut cfg = OfflineRecognizerConfig::default();
                cfg.model_config.transducer = OfflineTransducerModelConfig {
                    encoder: Some(files.encoder.to_string_lossy().into_owned()),
                    decoder: Some(files.decoder.to_string_lossy().into_owned()),
                    joiner: Some(joiner.to_string_lossy().into_owned()),
                };
                cfg.model_config.model_type = Some("nemo_transducer".into());
                cfg.model_config.tokens = Some(files.tokens.to_string_lossy().into_owned());
                cfg.model_config.num_threads = 2;
                cfg.decoding_method = Some("greedy_search".into());
                let rec = OfflineRecognizer::create(&cfg)
                    .ok_or_else(|| "Failed to initialize Parakeet offline recognizer".to_owned())?;
                Ok(Engine::Offline(rec))
            }
            LocalModelKind::OnlineTransducer => {
                let joiner = files
                    .joiner
                    .ok_or_else(|| "Missing joiner.int8.onnx".to_owned())?;
                let mut cfg = OnlineRecognizerConfig::default();
                cfg.model_config.transducer = OnlineTransducerModelConfig {
                    encoder: Some(files.encoder.to_string_lossy().into_owned()),
                    decoder: Some(files.decoder.to_string_lossy().into_owned()),
                    joiner: Some(joiner.to_string_lossy().into_owned()),
                };
                cfg.model_config.tokens = Some(files.tokens.to_string_lossy().into_owned());
                cfg.model_config.num_threads = 2;
                cfg.decoding_method = Some("greedy_search".into());
                let rec = OnlineRecognizer::create(&cfg)
                    .ok_or_else(|| "Failed to initialize streaming recognizer".to_owned())?;
                Ok(Engine::Online(rec))
            }
        }
    }

    pub fn transcribe(
        engine: &Engine,
        sample_rate_hz: u32,
        samples: &[f32],
    ) -> Result<String, String> {
        match engine {
            Engine::Offline(rec) => {
                let stream = rec.create_stream();
                stream.accept_waveform(sample_rate_hz as i32, samples);
                rec.decode(&stream);
                Ok(stream
                    .get_result()
                    .map(|r| r.text.trim().to_owned())
                    .unwrap_or_default())
            }
            Engine::Online(rec) => {
                let stream = rec.create_stream();
                stream.accept_waveform(sample_rate_hz as i32, samples);
                stream.input_finished();
                while rec.is_ready(&stream) {
                    rec.decode(&stream);
                }
                Ok(rec
                    .get_result(&stream)
                    .map(|r| r.text.trim().to_owned())
                    .unwrap_or_default())
            }
        }
    }
}

fn send_response(stdout: &mut BufWriter<io::StdoutLock<'_>>, resp: &WorkerResponse) {
    if let Ok(bytes) = serde_json::to_vec(resp) {
        let _ = write_frame(stdout, &bytes);
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("[yap-local-stt] {msg}");
            return ExitCode::from(2);
        }
    };

    #[cfg(feature = "sherpa-runtime")]
    let engine = if args.selftest {
        None
    } else {
        match runtime::load_engine(&args.model_dir, args.model_id.as_deref(), args.model_kind) {
            Ok(eng) => {
                trim_worker_memory();
                Some(eng)
            }
            Err(err) => {
                eprintln!("[yap-local-stt] load_error={err}");
                return ExitCode::FAILURE;
            }
        }
    };

    let (tx, rx) = mpsc::channel::<Incoming>();
    thread::Builder::new()
        .name("yap-local-stt-stdin".into())
        .spawn(move || {
            let stdin = io::stdin();
            let mut reader = BufReader::new(stdin.lock());
            loop {
                match read_frame(&mut reader) {
                    Ok(Some(frame)) => {
                        if tx.send(Incoming::Frame(frame)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {
                        let _ = tx.send(Incoming::Eof);
                        break;
                    }
                    Err(err) => {
                        let _ = tx.send(Incoming::Error(err.to_string()));
                        break;
                    }
                }
            }
        })
        .expect("stdin reader thread");

    let stdout_raw = io::stdout();
    let mut stdout = BufWriter::new(stdout_raw.lock());
    let idle_timeout = Duration::from_secs(args.idle_timeout_secs);
    let soft_trim_delay = Duration::from_secs(30);
    let mut trimmed_while_idle = false;

    // Two-stage idle wait: avoid trimming active ONNX pages right after every dictation,
    // trim once after 30 s of inactivity, then exit cleanly at `idle_timeout` so Windows
    // frees 100% of ONNX RAM.
    loop {
        let msg = if idle_timeout > soft_trim_delay && !trimmed_while_idle {
            match rx.recv_timeout(soft_trim_delay) {
                Ok(m) => m,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if !args.selftest {
                        trim_worker_memory();
                    }
                    trimmed_while_idle = true;
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let remaining = if trimmed_while_idle {
                idle_timeout.saturating_sub(soft_trim_delay)
            } else {
                idle_timeout
            };
            match rx.recv_timeout(remaining) {
                Ok(m) => m,
                Err(_) => break,
            }
        };
        trimmed_while_idle = false;
        let frame = match msg {
            Incoming::Frame(bytes) => bytes,
            Incoming::Eof => break,
            Incoming::Error(err) => {
                send_response(
                    &mut stdout,
                    &WorkerResponse {
                        ok: false,
                        text: String::new(),
                        error: Some(err),
                        selftest: args.selftest,
                    },
                );
                break;
            }
        };

        let req = match serde_json::from_slice::<WorkerRequest>(&frame) {
            Ok(r) => r,
            Err(err) => {
                send_response(
                    &mut stdout,
                    &WorkerResponse {
                        ok: false,
                        text: String::new(),
                        error: Some(format!("Invalid request: {err}")),
                        selftest: args.selftest,
                    },
                );
                continue;
            }
        };

        match req {
            WorkerRequest::Ping => {
                send_response(
                    &mut stdout,
                    &WorkerResponse {
                        ok: true,
                        text: String::new(),
                        error: None,
                        selftest: args.selftest,
                    },
                );
            }
            WorkerRequest::Shutdown => {
                send_response(
                    &mut stdout,
                    &WorkerResponse {
                        ok: true,
                        text: String::new(),
                        error: None,
                        selftest: args.selftest,
                    },
                );
                break;
            }
            WorkerRequest::Transcribe {
                sample_rate_hz,
                pcm_byte_len,
                ..
            } => {
                let mut pcm_bytes = match rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(Incoming::Frame(bytes)) if bytes.len() == pcm_byte_len => bytes,
                    Ok(Incoming::Frame(_)) => {
                        send_response(
                            &mut stdout,
                            &WorkerResponse {
                                ok: false,
                                text: String::new(),
                                error: Some("PCM byte length mismatch".into()),
                                selftest: args.selftest,
                            },
                        );
                        continue;
                    }
                    _ => break,
                };

                let resp = if args.selftest {
                    WorkerResponse {
                        ok: true,
                        text: "selftest transcript".into(),
                        error: None,
                        selftest: true,
                    }
                } else {
                    #[cfg(feature = "sherpa-runtime")]
                    {
                        let result = yap_stt_local::protocol::le_bytes_to_f32(&pcm_bytes)
                            .map_err(|e| e.to_string())
                            .and_then(|mut floats| {
                                let res = runtime::transcribe(
                                    engine.as_ref().expect("engine loaded"),
                                    sample_rate_hz,
                                    &floats,
                                );
                                floats.fill(0.0);
                                res
                            });
                        match result {
                            Ok(text) => WorkerResponse {
                                ok: true,
                                text,
                                error: None,
                                selftest: false,
                            },
                            Err(err) => WorkerResponse {
                                ok: false,
                                text: String::new(),
                                error: Some(err),
                                selftest: false,
                            },
                        }
                    }
                    #[cfg(not(feature = "sherpa-runtime"))]
                    {
                        let _ = sample_rate_hz;
                        WorkerResponse {
                            ok: false,
                            text: String::new(),
                            error: Some(
                                "This worker was built without sherpa-runtime feature".into(),
                            ),
                            selftest: false,
                        }
                    }
                };

                zeroize_pcm_bytes(&mut pcm_bytes);
                send_response(&mut stdout, &resp);
            }
        }
    }

    ExitCode::SUCCESS
}
