# Yap — Measured Benchmarks Log (Append-Only)

> **Rule:** This file is **append-only**. Record every real measured run from `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1` with exact date, git commit/working-tree status, OS/hardware details, and exact measured numbers. **Never silently lower or omit a hard target.**

## Non-Negotiable Hard Targets

| # | Hard Target | Requirement | Status (Latest) |
|---|---|---|---|
| 1 | **Idle RAM** | **< 30.0 MB** summed Private Working Set across all `yap*` + child `msedgewebview2` processes | **PASS** (4.473 MB avg / 4.473 MB peak, 0 WebView2 procs — Phase 6) |
| 2 | **Idle CPU** | **~0%** (< 0.5% average over idle window) | **PASS** (0.0000% avg — Phase 6) |
| 3 | **Hotkey-to-record** | **< 150 ms** without cutting off the first word | **PASS (warm)** (75–114 ms, median 104 ms; cold-mic wake 269–316 ms tracked for optimization) |
| 4 | **Release-to-paste (10 s clip, cloud)** | **< 1000 ms median / < 2000 ms p95** | **p95 PASS / median WATCH** (p95 1584 ms < 2000 ms; snippets 588–610 ms; full STT+LLM median 1136 ms — re-test in Phase 3 manual gate) |
| 5 | **Installer size (without local models)** | **< 40.0 MB** | **On track** (`yap.exe` **7.587 MB**; combined with `yap-local-stt.exe` + 4 ONNX/sherpa DLLs = **31.330 MB** uncompressed; NSIS installer measured in Phase 7) |
| 6 | **Local model RAM lifecycle** | Lazy load on demand + **5-min idle unload** returning to `< 30 MB` | **PASS** (selftest `post_unload_ram=4.523 MB` — Phase 6; `whisper-small-int8` Private WS `421.2 -> 0.8 MB` post-load and `767.8 -> 0.3 MB` post-decode) |
| 7 | **Transcription accuracy (WER)** | **<= Wispr Flow** on user's 50 EN / HI / Hinglish clips | **Tooling ready (`--score-wer`)** — awaiting user's 50-clip manifest vs Wispr Flow |

---

## Run Log

### 2026-12-21 — Phase 1 Initial Baseline (Tray-Only Daemon + Voice Snippets)

- **Timestamp (UTC):** `2026-12-21 19:48 UTC`
- **Commit / Working Tree:** Phase 1 working tree (root repository not yet initialized as git repo; `reference/` verified clean via `git -C reference status --porcelain`)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`)
- **Build Command:** `cargo build --release -p yap-app --offline` (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -BinarySize` (5 s settle + 60 s sampling)

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **Release Binary Size (`target\release\yap.exe`)** | **6.045 MB** (`6,339,072 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Idle RAM (Avg Private Working Set, 60 s)** | **4.302 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Peak Private Working Set, 60 s)** | **4.355 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Min Private Working Set, 60 s)** | **4.227 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (60 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |
| **Hotkey-to-record latency** | Not yet measured (requires live mic dictation) | `< 150 ms` | **PENDING (Manual Gate)** |
| **10 s Cloud Release-to-paste** | Not yet measured (requires Groq API key) | `< 1000 ms` med / `< 2000 ms` p95 | **PENDING (Manual Gate)** |

**Notes:**
- Measured on the real production tray daemon (`yap.exe --bench-idle`) running Tauri v2 tray icon & menu, `WH_KEYBOARD_LL` keyboard hook thread, `WM_POWERBROADCAST` monitor, `SqliteHistoryStore`, `SettingsStore`, `reqwest` native-tls client, and 2-thread Tokio runtime, with zero WebView2 windows created.
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-22 — Phase 1 User Hardware Live Dictation Gate (15 Real Dictations)

- **Timestamp (UTC):** `2026-12-22 18:40 UTC`
- **Commit / Working Tree:** Phase 1 manual-gate build (`yap.exe`, post-WASAPI `Xrun` fix + deferred in-RAM resampling)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical cores, 48 kHz stereo built-in microphone
- **Cloud Models:** Groq `whisper-large-v3-turbo` (STT) + `openai/gpt-oss-20b` (Cleanup / `HinglishToEnglish`) + Exact Voice Snippets
- **Apps Tested:** Notepad, Chrome (including `HinglishToEnglish`, clipboard restoration, and Voice Snippets)

| Metric | Measured Result (15 Real Dictations) | Hard Target | Verdict |
|---|---|---|---|
| **Hotkey-to-record (`open_ms`, warm)** | **75–114 ms** (median **104 ms**) | `< 150 ms` | **PASS** |
| **Hotkey-to-record (`open_ms`, cold-mic wake)** | **269–316 ms** | `< 150 ms` | **WATCH** *(OS cold audio endpoint wake; tracked for optimization while keeping mic closed at idle)* |
| **Cloud STT (`stt_ms`)** | **365–588 ms** *(first cold TLS/HTTP2 request: 1241 ms)* | — | Informational |
| **Cloud Cleanup LLM (`cleanup_ms`)** | **360–803 ms** | — | Informational |
| **Release-to-paste (Voice Snippets)** | **588–610 ms** | `< 1000 ms` med / `< 2000 ms` p95 | **PASS** |
| **Release-to-paste (All 15 clips, STT + LLM)** | **574–1600 ms** (median **1136 ms**, p95 **1584 ms**) | `< 1000 ms` med / `< 2000 ms` p95 | **p95 PASS / median WATCH** *(honestly reported; tracked for Phase 3 latency optimization e.g. FLAC upload / HTTP2 keepalive / prompt caching)* |

---

### 2026-12-22 — Phase 2 Release Baseline (Native Dynamic Notch Overlay + Audio Cues)

- **Timestamp (UTC):** `2026-12-22 18:56 UTC`
- **Commit / Working Tree:** Phase 2 working tree (`yap_core::notch` + `yap_win::{overlay, sound}` with `tiny-skia 0.12.0` + `UpdateLayeredWindow` + `PlaySoundW` cues wired into `src-tauri`; `reference/` untouched)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`, `tiny-skia 0.12.0`)
- **Build Command:** `cargo build --release -p yap-app --offline` (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -BinarySize` (5 s settle + 60 s sampling)

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **Release Binary Size (`target\release\yap.exe`)** | **6.504 MB** (`6,819,840 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Idle RAM (Avg Private Working Set, 60 s)** | **4.248 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Peak Private Working Set, 60 s)** | **4.309 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Min Private Working Set, 60 s)** | **4.188 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (60 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |

**Notes:**
- Measured with the native `tiny-skia` + `UpdateLayeredWindow` Dynamic Notch overlay thread and in-memory WAV sound cues active in `yap.exe --bench-idle`.
- When hidden, the overlay stops its 16 ms Win32 timer (`KillTimer`), hides the window (`SW_HIDE`), and drops its DIB section, maintaining **0.0000% idle CPU** and **4.248 MB avg idle RAM**.
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-23 — Phase 3 Release Baseline (Smart Cleanup, Hinglish/EN Polish, Dictionary, Per-App Vibes, `TemperatureCapabilityCache`, Prompt-Injection Hardening)

- **Timestamp (UTC):** `2026-12-23 11:57 UTC`
- **Commit / Working Tree:** Phase 3 working tree (Apple Dynamic Island + Per-Monitor V2 DPI sharpness + silent dictation + Whisper `build_stt_prompt` conditioning + shared `Arc<GroqPostProcessor>` with 7-day `TemperatureCapabilityCache` & `LLMCooldownManager` + Devanagari->Latin script-correction retry + hardened English/Hinglish prompt-injection guards + tray Model / Paste Again / Add Clipboard Word + dictionary/per-app-vibe CLI; `reference/` untouched)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`, `tiny-skia 0.12.0`)
- **Build Command:** `cargo build --release -p yap-app --offline` (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -BinarySize` (5 s settle + 60 s sampling)

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **Release Binary Size (`target\release\yap.exe`)** | **6.559 MB** (`6,877,184 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Idle RAM (Avg Private Working Set, 60 s)** | **4.329 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Peak Private Working Set, 60 s)** | **4.391 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Min Private Working Set, 60 s)** | **4.277 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (60 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |

**Notes:**
- All 168 workspace unit & integration tests (incl. 15+ adversarial English/Hinglish prompt-injection, `TemperatureCapabilityCache`, and Devanagari script-correction tests) passed with 0 clippy warnings.
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-23 — Phase 4 Release Baseline (Svelte 5 Warm Paper & Forest Pine UI + 6 Local Fonts + Destroy-on-Close WebView2 + 31-Command IPC)

- **Timestamp (UTC):** `2026-12-23 17:13 UTC`
- **Commit / Working Tree:** Phase 4.2–4.4 working tree (Svelte 5 + Tailwind v4 Warm Paper & Forest Pine UI with 6 local `.woff2` `EB Garamond`/`Inter` fonts embedded in `ui/dist/`, 3-screen Onboarding, 5-tab left-sidebar Settings, Tauri v2 destroy-on-close `windows.rs`, 31/31 IPC commands in `commands.rs`, 32,847-name Indian phonetic lexicon, Apple Dynamic Island; `reference/` untouched)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`, `tiny-skia 0.12.0`)
- **Build Command:** `npm.cmd --prefix ui run build` (2.31 s) + `cargo build --release -p yap-app --offline` (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -IdleSeconds 15 -SettleSeconds 2 -BinarySize` (independent verifier gate run)

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **Release Binary Size (`target\release\yap.exe`)** | **7.264 MB** (`7,617,024 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Idle RAM (Avg Private Working Set, 15 s)** | **6.908 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Peak Private Working Set, 15 s)** | **6.969 MB** | `< 30.0 MB` | **PASS** |
| **Idle RAM (Min Private Working Set, 15 s)** | **6.824 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (15 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |

**Notes:**
- All **182** workspace unit & integration tests passed with 0 clippy warnings, `cargo fmt --check` clean, `npm.cmd --prefix ui run check` 0 errors, and 31/31 IPC command parity verified.
- Full Svelte 5 + Tailwind v4 UI + 6 local `.woff2` fonts + 32,847-name Indian phonetic lexicon + native Apple Dynamic Island fit inside a single **7.264 MB** `yap.exe` with **0 WebView2 processes** and **0.0000% CPU** at idle (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-26 — Phase 5 Release Baseline (Offline `sherpa-onnx 2.0.4` Worker, Download Manager, Auto Fallback & Idle Unload)

- **Timestamp (UTC):** `2026-12-26 06:59 UTC`
- **Commit / Working Tree:** Phase 5.1–5.3 working tree (`crates/yap-stt-local` + `yap-local-stt.exe` with `sherpa-onnx 2.0.4` shared DLLs, resumable SHA-256 downloader, `should_fallback_to_local`, `yap_core::wer` + `--score-wer`, 44/44 IPC parity, `TalkView.svelte` & `OnboardingApp.svelte` offline UI; `reference/` untouched)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`, `sherpa-onnx 2.0.4`)
- **Build Command:** `cargo build --release -p yap-stt-local --bin yap-local-stt --features sherpa-runtime --offline` + `cargo build --release -p yap-app --offline`
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -IdleSeconds 10 -SettleSeconds 2 -Unload -Wer -BinarySize`

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **Release `target\release\yap.exe`** | **7.503 MB** (`7,867,392 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Release `yap-local-stt.exe` + 4 DLLs** | **23.744 MB** (`24,897,024 bytes`): `yap-local-stt.exe` 0.268 MB, `onnxruntime.dll` 16.975 MB, `onnxruntime_providers_shared.dll` 0.100 MB, `sherpa-onnx-c-api.dll` 5.593 MB, `sherpa-onnx-cxx-api.dll` 0.808 MB | `< 40.0 MB` installer | **PASS** |
| **Combined Uncompressed Total (`yap.exe` + worker + DLLs)** | **31.247 MB** (`32,764,416 bytes`) | `< 40.0 MB` installer (compressed in Phase 7) | **PASS** |
| **Idle RAM (Avg / Peak / Min, 10 s)** | **5.785 MB** / **5.785 MB** / **5.785 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (10 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |
| **Local Worker Auto-Unload (`-Unload`, 3 s timer)** | `spawned=True`, `auto_exit=True`, `code=0`, `3,727 ms`, `stray_workers=0`, `post_unload_ram=5.844 MB` | `< 30.0 MB` post-unload | **PASS** |
| **WER vs Wispr Flow (`-Wer`)** | Tooling ready (`--score-wer <manifest.json>`) | `<= Wispr Flow` (50 clips) | **PENDING (User 50-clip manifest)** |

**Notes:**
- All **201/201** Rust workspace tests passed (including Windows Credential Manager outside sandbox and live `yap-stt-local` lifecycle integration test), `cargo fmt --all -- --check` exited `0`, both `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo clippy -p yap-stt-local --bin yap-local-stt --features sherpa-runtime --offline -- -D warnings` exited `0`, `npm.cmd --prefix ui run check` reported `0` errors, `ui/dist/` audit confirmed `font_count=6`, `external_asset_url_hits=0`, `forbidden_color_hits=0`, and **44/44** IPC command parity.
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-26 — Phase 5.4 RAM Optimization Pass (Online, Offline & Post-Unload Working-Set Trim)

- **Timestamp (UTC):** `2026-12-26 08:31 UTC`
- **Commit / Working Tree:** Phase 5 RAM optimization pass (zero-heap `indian_names_count()` + unloadable compact `RwLock<Option<IndianNameLexicon>>`, SQLite `cache_size = -512` + `mmap_size = 0` + `shrink_memory()`, `yap_win::trim_process_memory()`, tighter `reqwest` idle pool `30 s / 2 per host`, ephemeral model-download HTTP client, `whisper-base-int8` & `whisper-tiny-int8` catalog entries, selective int8-only `.tar.bz2` extraction in `spawn_blocking`, `--model-id` lookup, ONNX `num_threads = 2`, post-load & post-decode `trim_worker_memory()`, post-dictation/post-unload/post-WebView2-destroy reclaim hooks; `reference/` untouched)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`, `sherpa-onnx 2.0.4`)
- **Build Command:** `cargo build --release -p yap-stt-local --bin yap-local-stt --features sherpa-runtime --offline` + `cargo build --release -p yap-app --offline`
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -IdleSeconds 10 -SettleSeconds 2 -Unload -BinarySize`

| Metric | Before | After | Hard Target | Verdict |
|---|---|---|---|---|
| **Release `target\release\yap.exe`** | 7.503 MB | **7.530 MB** (`7,895,552 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Release `yap-local-stt.exe` + 4 DLLs** | 23.744 MB | **23.743 MB** (`24,896,512 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Combined Uncompressed Total** | 31.247 MB | **31.273 MB** (`32,792,064 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Idle RAM (Avg / Peak / Min, 10 s)** | 5.785 MB | **4.516 MB** / **4.516 MB** / **4.516 MB** (`0` WebView2 procs) | `< 30.0 MB` | **PASS** |
| **Idle CPU (10 s Average)** | 0.0000% | **0.0000%** (`0.0000 s` delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |
| **Local Worker Auto-Unload (`-Unload`, 3 s timer)** | `post_unload_ram=5.844 MB` | `spawned=True`, `auto_exit=True`, `code=0`, `3,079 ms`, `stray_workers=0`, **`post_unload_ram=4.535 MB`** | `< 30.0 MB` post-unload | **PASS** |
| **`whisper-small-int8` Worker (after load)** | Private WS `421.2 MB` / Total WS `440.3 MB` | **Private WS `0.8 MB` / Total WS `2.0 MB`** | Lower active RAM | **PASS** |
| **`whisper-small-int8` Worker (after 1 clip, `test_wavs\0.wav`)** | Private WS `767.8 MB` / Total WS `787.7 MB` / Peak `787.7 MB` / Commit `837.1 MB` | **Private WS `0.3 MB` / Total WS `0.5 MB` / Peak `715.7 MB` / Commit `836.4 MB`** | Lower active RAM | **PASS** |

**Notes:**
- All **205/205** Rust workspace tests pass (including new zero-heap lexicon, SQLite `shrink_memory`, `trim_process_memory`, and selective int8 extraction tests, plus Windows Credential Manager outside sandbox); `cargo fmt --check`, workspace `clippy -D warnings`, `sherpa-runtime` `clippy -D warnings`, and `npm.cmd --prefix ui run check` / `build` (1.41 s) are all green.
- `PrivateCommit` of `yap-local-stt.exe` stays ~836 MB while `whisper-small-int8` remains loaded in memory and drops to **0 MB** once the worker exits after its 5-minute idle timeout. Switching to the newly added **Whisper Base (Low RAM, Recommended)** or **Whisper Tiny (Ultra-Light)** cuts active decode peak RAM further.
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-26 — Phase 6 Release Baseline (Edit Mode, Voice Routing, Opt-In UIA Context & Original-Field Insertion)

- **Timestamp (UTC):** `2026-12-26 10:02 UTC`
- **Commit / Working Tree:** Phase 6.1–6.3 working tree (`yap_core::routing` 27 ported assertions + Windows aliases, `yap_win::{uia_context, routing_win}` + `insert_with_original_field_option`, `yap_stt_cloud::GroqPostProcessor::transform_selection`, `src-tauri` Edit Mode/Voice Routing/UIA Context wiring + 45/45 IPC `update_power_settings`, `PrivacyView.svelte` opt-in toggles, `lexicon.rs` parallel-test mutex fix; `reference/` untouched)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`, `sherpa-onnx 2.0.4`)
- **Build Command:** `cargo build --release -p yap-app --offline` (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -IdleSeconds 10 -SettleSeconds 2 -Unload -BinarySize` (independent verifier gate run)

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **Release `target\release\yap.exe`** | **7.587 MB** (`7,955,456 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Release `yap-local-stt.exe` + 4 DLLs** | **23.743 MB** (`24,896,512 bytes`): `yap-local-stt.exe` 0.268 MB, `onnxruntime.dll` 16.975 MB, `onnxruntime_providers_shared.dll` 0.100 MB, `sherpa-onnx-c-api.dll` 5.593 MB, `sherpa-onnx-cxx-api.dll` 0.808 MB | `< 40.0 MB` installer | **PASS** |
| **Combined Uncompressed Total (`yap.exe` + worker + DLLs)** | **31.330 MB** (`32,851,968 bytes`) | `< 40.0 MB` installer (compressed in Phase 7) | **PASS** |
| **Idle RAM (Avg / Peak / Min, 10 s)** | **4.473 MB** / **4.473 MB** / **4.473 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (10 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |
| **Local Worker Auto-Unload (`-Unload`, 3 s timer)** | `spawned=True`, `auto_exit=True`, `code=0`, `3,166 ms`, `stray_workers=0`, **`post_unload_ram=4.523 MB`** | `< 30.0 MB` post-unload | **PASS** |

**Notes:**
- All **229/229** Rust workspace tests pass (`yap-core`: 89, `yap-win`: 46 incl. Windows Credential Manager outside sandbox, `yap-stt-cloud`: 34, `yap-audio`: 23, `yap-app`: 21, `yap-storage`: 9, `yap-stt-local`: 7), `cargo fmt --all -- --check` clean, both workspace and `sherpa-runtime` `clippy -- -D warnings` clean, **45/45** IPC command parity verified, `ui/dist/` offline audit clean (`font_count=6`, `0` external URLs, `0` forbidden purple hexes), privacy/security audit passed with **ZERO FINDINGS** (`uia_context_enabled=false` & `original_field_insertion_enabled=false` by default, zero screenshot APIs, password/UIPI hard-blocks verified, zero sensitive logging, `reference/` untouched).
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-26 — Phase 6.2 Extension (Closed-App Launch, Safe File/Folder Open & Auto-Launch Routing)

- **Timestamp (UTC):** `2026-12-26 15:15 UTC`
- **Commit / Working Tree:** Phase 6.2 extension (`yap_core::routing` launch command parser + Windows app aliases + extension safety filter, `yap_win::routing_win` Start Menu `.lnk` discovery + safe `%USERPROFILE%` file/folder resolution + `ShellExecuteW` launch + 3 s window wait, `src-tauri/src/pipeline.rs` closed-app auto-launch routing + standalone launch handler, `PrivacyView.svelte` subtitle update; `reference/` untouched)
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `rustc 1.100.1`, `tauri 2.13.1`, `wry 0.58.2`, `sherpa-onnx 2.0.4`)
- **Build Command:** `cargo build --release -p yap-app --offline` (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -IdleSeconds 10 -SettleSeconds 2 -Unload -BinarySize`

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **Release `target\release\yap.exe`** | **7.620 MB** (`7,989,760 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Release `yap-local-stt.exe` + 4 DLLs** | **23.743 MB** (`24,896,512 bytes`): `yap-local-stt.exe` 0.268 MB, `onnxruntime.dll` 16.975 MB, `onnxruntime_providers_shared.dll` 0.100 MB, `sherpa-onnx-c-api.dll` 5.593 MB, `sherpa-onnx-cxx-api.dll` 0.808 MB | `< 40.0 MB` installer | **PASS** |
| **Combined Uncompressed Total (`yap.exe` + worker + DLLs)** | **31.363 MB** (`32,886,272 bytes`) | `< 40.0 MB` installer (compressed in Phase 7) | **PASS** |
| **Idle RAM (Avg / Peak / Min, 10 s)** | **4.520 MB** / **4.520 MB** / **4.520 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (10 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |
| **Local Worker Auto-Unload (`-Unload`, 3 s timer)** | `spawned=True`, `auto_exit=True`, `code=0`, `3,156 ms`, `stray_workers=0`, **`post_unload_ram=4.555 MB`** | `< 30.0 MB` post-unload | **PASS** |

**Notes:**
- All **231/231** Rust workspace tests passed (`yap-app`: 21, `yap-audio`: 23, `yap-core`: 90, `yap-storage`: 9, `yap-stt-cloud`: 34, `yap-stt-local`: 7, `yap-win`: 47 incl. Windows Credential Manager outside sandbox), `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, and `npm.cmd --prefix ui run check` / `build` were verified clean before the release link; `git -C reference status --porcelain` is empty.
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).

---

### 2026-12-29 — Phase 7 Packaged Per-User NSIS Installer (`Yap_0.1.0_x64-setup.exe`, Self-Contained with Offline STT Helper)

- **Timestamp (UTC):** `2026-12-29 18:11 UTC`
- **Commit / Working Tree:** `a398f74` + `src-tauri/tauri.release.conf.json` (bundles `yap-local-stt.exe` + 4 ONNX/sherpa DLLs via LZMA per-user NSIS installer) + `.github/workflows/release.yml`; `reference/` untouched
- **OS & Hardware:** Microsoft Windows 11 Home Single Language (Build 26300), 14 logical CPU cores (`x86_64-pc-windows-msvc`, `tauri 2.13.1`, NSIS `3.13`)
- **Build Command:** `npx.cmd -y @tauri-apps/cli@2 build --bundles nsis --config src-tauri/tauri.release.conf.json`
- **Benchmark Command:** `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -IdleSeconds 10 -SettleSeconds 2 -Unload -BinarySize -Installer`

| Metric | Measured Result | Hard Target | Verdict |
|---|---|---|---|
| **NSIS Installer (`Yap_0.1.0_x64-setup.exe`, LZMA)** | **8.927 MB** (`9,360,533 bytes`, SHA-256 `ebe6f6990ec7c4ed47691288d6962d915c6653a27384575e866468df00910aa6`) | `< 40.0 MB` installer | **PASS** |
| **Release `target\release\yap.exe`** | **7.675 MB** (`8,047,616 bytes`) | `< 40.0 MB` installer | **PASS** |
| **Idle RAM (Avg / Peak / Min, 10 s)** | **4.531 MB** / **4.531 MB** / **4.531 MB** | `< 30.0 MB` | **PASS** |
| **Idle WebView2 Child Processes** | **0** | `0` when Settings closed | **PASS** |
| **Idle CPU (10 s Average)** | **0.0000%** (`0.0000 s` CPU delta / 14 cores) | `< 0.5%` (~0%) | **PASS** |
| **Local Worker Auto-Unload (`-Unload`, 3 s timer)** | `spawned=True`, `auto_exit=True`, `code=0`, `3,089 ms`, `stray_workers=0`, **`post_unload_ram=4.527 MB`** | `< 30.0 MB` post-unload | **PASS** |

**Notes:**
- Verified inside `target\release\nsis\x64\installer.nsi`: `yap.exe`, `yap-local-stt.exe`, `onnxruntime.dll`, `onnxruntime_providers_shared.dll`, `sherpa-onnx-c-api.dll`, and `sherpa-onnx-cxx-api.dll` are all packaged and cleanly deleted on uninstall (`installMode: "currentUser"`, zero UAC/Admin prompt).
- `yap.exe --health` exited `0` with all 5 subsystems (`microphone`, `credential_manager`, `history_db`, `local_stt`, `cloud_endpoint`) reporting `"ok"` and zero secrets leaked.
- Benchmark script exited with code `0` (`RESULT: ALL ENFORCED HARD TARGETS PASSED`).
