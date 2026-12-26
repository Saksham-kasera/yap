# Yap — Session-Resumable Task Checklist

**Spec:** [`ARCHITECTURE.md`](file:///c:/Users/kaser/Downloads/HushFlow/ARCHITECTURE.md) | **Plan:** [`PLAN.md`](file:///c:/Users/kaser/Downloads/HushFlow/PLAN.md) | **Rules:** [`AGENTS.md`](file:///c:/Users/kaser/Downloads/HushFlow/AGENTS.md)

## Next Step
> **Phase 6.5 Manual Verification Gate — waiting on user's live Edit Mode test in VS Code/Chrome/Word, Voice Routing test (`"type in Terminal, git status"` / `"search ... on Google"`), Privacy tab check verifying Active Window Context & Original-Field Insertion are OFF by default, and optional Phase 5.4 50-clip EN / HI / Hinglish WER manifest vs Wispr Flow (`yap.exe --score-wer <manifest.json>` / `scripts\bench.ps1 -Wer -WerManifest <manifest.json>`).**

---

### Phase 0: Research & Plan
**Status:** complete
**Exit Gate:** Independent verifier approves all 4 docs + user signs off on plan and Open Questions.

- [x] Verify all 20 project skills are installed under `.agents/skills/` (`Get-ChildItem .agents\skills`)
- [x] Verify `reference/` (`nishant-Tiwari24/notype`) is present and strictly read-only
- [x] Run read-only local Windows toolchain verification (`rustc`, `cargo`, `rustup`, `node`, `npm`, MSVC `cl.exe`/`link.exe`, Windows SDK `10.0.26100.0`, WebView2 Runtime `159.0.4402.72`, PowerShell `Get-ExecutionPolicy`)
- [x] Analyze concrete `reference/` files (`AppState.swift`, `TranscriptionService.swift`, `PostProcessingService.swift`, `VoiceRoutingCore.swift`, `TranscriptTextCore.swift`, `AppTextInsertionCore.swift`, `ShortcutCore/`, `Tests/`, `LICENSE`, `ThirdPartyNotices.md`) + full feature-parity inventory
- [x] Research and verify cloud & local speech engines (Groq `whisper-large-v3-turbo`, `whisper-large-v3`, `openai/gpt-oss-20b`; `sherpa-onnx` int8 Parakeet TDT v3, Nemotron 3.5 ASR Streaming 0.6B, IndicConformer) and current Rust crate versions
- [x] Write [`ARCHITECTURE.md`](file:///c:/Users/kaser/Downloads/HushFlow/ARCHITECTURE.md) and [`AGENTS.md`](file:///c:/Users/kaser/Downloads/HushFlow/AGENTS.md)
- [x] Write [`PLAN.md`](file:///c:/Users/kaser/Downloads/HushFlow/PLAN.md) and [`TASKS.md`](file:///c:/Users/kaser/Downloads/HushFlow/TASKS.md) synced 100% with crate/module names
- [x] Pass independent Phase 0 verification review (`verifier` cross-check of all 4 docs)
- [x] **GATE:** User approved all 7 Phase 0 recommendations + 3 additions (Hinglish → English direct mode, full `reference/` feature parity, and animated Dynamic Notch overlay)

---

### Phase 1: Core Tray-Only Dictation Engine + Benchmarks + Pure-Logic Ports
**Status:** complete
**Exit Gate:** `cargo test --workspace` green; manual dictation passes in Notepad & Chrome; initial idle RAM (`< 30 MB`), idle CPU (`~0%`), hotkey-to-record (`< 150 ms`), and 10 s latency logged in `BENCHMARKS.md`; independent review passed.

- [x] **1.1 Workspace scaffold, `LICENSE` & single identity constant**
  - *Files:* `Cargo.toml`, `LICENSE` (MIT preserving `Nishant Tiwari` & `Zach Latta`), `.gitignore`, `crates/yap-core/src/identity.rs` (`APP_NAME = "Yap"`, `APP_SLUG`, `APP_ID`, `CONFIG_DIR_NAME`, `CREDENTIAL_PREFIX`, `TRAY_TOOLTIP`), `crates/yap-core/src/config.rs` (`LanguageMode` incl. `HinglishToEnglish`, `VibePreset::{Raw, Clean, Casual, Formal}`, `OverlayStyle::{DynamicNotch, BottomPill}`), `crates/yap-core/src/traits.rs` (`AudioBuffer` zeroed on Drop, `Transcriber`, `PostProcessor`, `TextInserter`, `SecretStore`, `HistoryStore`), stub crates (`yap-audio`, `yap-stt-cloud`, `yap-win`, `yap-storage`, `src-tauri`).
  - *Verified:* `cargo check --workspace` passes cleanly.
- [x] **1.2 Port `ShortcutCore` + tests to `crates/yap-core/src/shortcut.rs`**
  - *Tests:* Ported `ShortcutCore` + `ShortcutCleanupPreference` (hold, toggle, double-tap to lock `0.3 s`, Esc cancel, side-specific modifiers, specificity, key-repeat suppression).
  - *Verified:* Included in `yap-core` 45/45 passing tests.
- [x] **1.3 Port `TranscriptTextCore` STT parser, hallucination filter, sanitizer, `parse_transcript_commands` & Voice Snippets (`crates/yap-core/src/{transcript,snippets}.rs`)**
  - *Tests:* Ported `TranscriptionResponseParser` (JSON/UTF-8 fallback, 10 stock phrases + 34 multilingual `SubtitleCreditMatcher` credits strictly gated on numeric `no_speech_prob` in `0.1..=1.0`), `TranscriptOutputSanitizer` guards, trailing `"press enter"` command parser, 5-scenario adversarial prompt-injection suite, and **Voice Snippets** (`yap_core::snippets::apply_snippets`, exact & inline modes, 7 tests).
  - *Verified:* `cargo test -p yap-core` — 45 passed, 0 failed.
- [x] **1.4 Port `AppTextInsertionCore` & pipeline timing to `crates/yap-core/src/{insertion,pipeline,prompts,config}.rs`**
  - *Tests:* Ported `AppTextInsertionCore` (sticky `Unverified` anti-double-paste, UTF-16 & password gates), `RecordingCaptureTiming`, `WaveformAmplitude`, `ConfiguredTimeout`, `LLMCooldownManager`, `PostProcessingService` prompts (incl. `HinglishToEnglish` + randomized nonce delimiters), `TranscriptionErrorPresentation`, `APIConfigurationDraft`, and `SemanticVersion`.
  - *Verified:* `cargo test -p yap-core` — 45 passed, 0 failed.
- [x] **1.5 Implement `crates/yap-audio` (`cpal` + `rubato` + `hound`)**
  - *Scope:* WASAPI capture -> 16 kHz mono PCM16 in-RAM `AudioBuffer` & `Cursor<Vec<u8>>` WAV (zero temp files, zeroized on Drop); fast stream open (`open_latency_ms`) and dropped on stop (`~0%` idle CPU); live RMS callback; missing/unplugged mic errors.
  - *Verified:* `cargo test -p yap-audio` — 20 passed, 0 failed.
- [x] **1.6 Implement `crates/yap-stt-cloud` Groq STT & Cleanup LLM (`reqwest` `native-tls`)**
  - *Scope:* `GroqTranscriber` (`POST {baseURL}/audio/transcriptions`, `whisper-large-v3-turbo` default + `whisper-large-v3`, `verbose_json`, 20 s timeout, `GET {baseURL}/models` 10 s key validation, friendly HTTP errors, HTTPS enforcement) + `GroqPostProcessor` (`openai/gpt-oss-20b`, `HinglishToEnglish`, prompt-injection guards, 429 cooldown fallback).
  - *Verified:* `cargo test -p yap-stt-cloud` — 23 passed (12 `transcriber_tests` + 11 `post_processor_tests`), 0 failed.
- [x] **1.7 Implement `crates/yap-win` (`hook.rs`, `credentials.rs`, `insert.rs`, `power.rs`)**
  - *Scope:* Non-blocking `WH_KEYBOARD_LL` hook over bounded channel; `WindowsSecretStore` (`CredReadW`/`CredWriteW`/`CredDeleteW`); multi-format clipboard snapshot + Win+V exclusion formats + Ctrl+V + Unicode `SendInput` fallback + 1 s sequence-checked restore; UIPI elevated-window detection (graceful copy + notify, never elevate); UIA `IsPassword` + `ES_PASSWORD` block; `WM_POWERBROADCAST` power monitor.
  - *Verified:* `cargo test -p yap-win` — 23 passed, 0 failed.
- [x] **1.8 Implement `crates/yap-storage` & wire tray-only `src-tauri` (`yap.exe`) Phase 1 binary (zero WebView at idle)**
  - *Scope:* `SqliteHistoryStore` (FTS5 text-only, zero audio/BLOB columns, 7 tests), atomic non-secret JSON `SettingsStore`, Tauri v2 (`2.13.1` / `wry 0.58.2`) tray-only daemon (`"windows": []`, `api.prevent_exit()`), full pipeline incl. Voice Snippets before LLM cleanup, tray menu (Status, Pause/Resume, Vibe, Language incl. `Hinglish -> English`, Quit), and dev CLI flags (`--set-api-key`, `--check-key`, `--add-snippet`, `--list-snippets`, `--remove-snippet`, `--bench-idle`).
  - *Verified:* `cargo test -p yap-storage` (7 passed) + `cargo test -p yap-app` (9 passed) + `cargo build --release -p yap-app --offline` (6.045 MB `yap.exe`).
- [x] **1.9 Create `scripts/bench.ps1` and initial `BENCHMARKS.md` baseline**
  - *Scope:* PowerShell 5.1 benchmark runner (`-Idle`, `-BinarySize`, `-Latency`, `-Unload`, `-Wer`, `-Installer`) and append-only `BENCHMARKS.md`.
  - *Verified:* `powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -BinarySize` exited `0` — **Idle RAM: 4.302 MB avg / 4.355 MB peak (0 WebView2 procs)** `[PASS < 30 MB]`, **Idle CPU: 0.0000%** `[PASS < 0.5%]`, **Release `yap.exe`: 6.045 MB** `[PASS < 40 MB]`.
- [x] **1.10 Phase 1 Automated Independent Gate Review**
  - *Verified:* `cargo fmt --all -- --check` (exit 0), `cargo clippy --workspace --all-targets --offline -- -D warnings` (exit 0), `cargo test --workspace --offline` (**127 passed, 0 failed, 0 ignored**), privacy/security/MIT/`reference/` audit PASSED, and independent benchmark spot-check confirmed (4.242 MB RAM, 0.0000% CPU).
- [x] **1.11 GATE (Manual): User verification in Notepad + Chrome + Voice Snippets + Hinglish → English**
  - *Verified (Windows 11 Build 26300, 15 live dictations in Notepad & Chrome):* `HinglishToEnglish`, exact Voice Snippets, clipboard restore, double-tap lock, Esc cancel, and password-field block verified end-to-end. Warm `open_ms`: **75–114 ms (median 104 ms)** `[PASS < 150 ms]`; cold-mic wake **269–316 ms** *(tracked for optimization)*; `release_to_paste_ms`: **574–1600 ms** (median 1136 ms, p95 1584 ms; exact snippets **588–610 ms**). Minor Hinglish interpretation polish tracked for Phase 3.

---

### Phase 2: Native Animated Dynamic Notch Overlay, Tray & Audio Cues
**Status:** complete
**Exit Gate:** Dynamic Notch (and optional Bottom Pill) never steals focus across all 6 target apps; multi-monitor DPI crisp; idle RAM `< 30 MB` and idle CPU `~0%` still hold; independent review passed.

- [x] **2.1 Implement pure spring-physics animator & Per-Monitor V2 layout math (`crates/yap-core/src/notch.rs`)**
  - *Scope:* `NotchVisualState` (`Hidden`, `Listening { locked }`, `Thinking`, `Done`, `Error`), `SpringValue`, `NotchAnimator` (14 smoothed RMS waveform bars, auto-dismiss timers, `reduced_motion`, `is_animating() == false` when hidden), `compute_overlay_rect` (100%–200% DPI & negative multi-monitor coordinates), strict palette constants (`NotchPalette`).
  - *Verified:* `cargo test -p yap-core --offline` — 54 passed, 0 failed (+6 new `notch` tests).
- [x] **2.2 Implement native `tiny-skia 0.12` + `UpdateLayeredWindow` Dynamic Notch (`crates/yap-win/src/overlay.rs`) & subtle WAV cues (`crates/yap-win/src/sound.rs`)**
  - *Scope:* `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT`, `WM_MOUSEACTIVATE => MA_NOACTIVATE`, `SW_SHOWNOACTIVATE`; top-center spring-morphing Dynamic Notch + Bottom Pill in `#1A1530` with 1 px luminous border, holographic gradient (`#8B7BFF -> #5CE1E6 -> #FF8AD8`) **ONLY** on live recording waveform bars; Per-Monitor V2 DPI + `SPI_GETCLIENTAREAANIMATION`; `KillTimer` + `SW_HIDE` + DIB drop when hidden (`0.00%` idle CPU); `NotchOverlayHandle` incl. lock-free `push_rms` & `preview_demo()`; synthesized in-memory `<85 ms` WAV chimes via `PlaySoundW(SND_MEMORY | SND_ASYNC)` (zero disk writes).
  - *Verified:* `cargo test -p yap-win --offline` — 31 passed, 0 failed (+5 `overlay` tests + 3 `sound` tests).
- [x] **2.3 Wire Dynamic Notch, audio cues, tray polish (`Overlay` / `Preview Dynamic Notch` / `Sound Effects`) & `--preview-notch` CLI in `src-tauri`**
  - *Scope:* Triggers `show_listening` + start cue before WASAPI open (`<15 ms`), live RMS callback to waveform, lock/thinking/done/error/cancel transitions; tray menu items & persisted `config.json` prefs; `--preview-notch` CLI demo; appended Phase 1 live dictation row + Phase 2 60 s baseline row to `BENCHMARKS.md`.
  - *Verified:* `cargo build --release -p yap-app --offline` (6.504 MB `yap.exe`); `scripts\bench.ps1 -Idle -BinarySize` (60 s) exited `0` — **Idle RAM: 4.248 MB avg / 4.309 MB peak (0 WebView2 procs)** `[PASS < 30 MB]`, **Idle CPU: 0.0000%** `[PASS < 0.5%]`, **Release `yap.exe`: 6.504 MB** `[PASS < 40 MB]`.
- [x] **2.4 Phase 2 Automated Independent Gate Review**
  - *Verified:* `cargo fmt --all -- --check` (exit 0), `cargo clippy --workspace --all-targets --offline -- -D warnings` (exit 0), `cargo test --workspace --offline` (**148 passed, 0 failed, 0 ignored**), zero-WebView2/focus-steal/idle-timer/palette/privacy/`reference/` audit PASSED, independent 10 s verifier benchmark confirmed (4.309 MB RAM, 0.0000% CPU, 6.504 MB binary).
- [x] **2.5 GATE (Manual): User verification of Dynamic Notch, focus-steal, tray switch & `Esc` cancel**
  - *Verified (user-approved on Windows 11):* Apple Dynamic Island `design.md` pure `#000000` redesign, Per-Monitor V2 DPI sharpness fix (2× supersampled text + device-pixel snapping), 100% silent start/stop, **150/150 tests passing**, **4.28 MB idle RAM**, **0.0000% idle CPU**, and **6.51 MB release binary**.

---

### Phase 3: Smart Text Cleanup, Vibes, Languages (incl. Hinglish → English), Dictionary, Snippets & Prompt-Injection Hardening
**Status:** complete
**Exit Gate:** All unit & adversarial prompt-injection tests pass; English, Hindi, Hinglish, and Hinglish → English clips look natural; 10 s release-to-paste `< 1 s` median / `< 2 s` p95 logged in `BENCHMARKS.md`; independent review passed.

- [x] **3.1 Smart cleanup prompts, Hinglish/EN polish, `TemperatureCapabilityCache`, Devanagari → Latin guard & `build_stt_prompt` (`crates/yap-core`)**
  - *Scope:* Base cleanup contract, 4 Vibes (**Raw, Clean, Casual, Formal** + **per-app vibe** + per-shortcut override; custom prompt override under collapsed Advanced options), 5 Languages (**Auto, English, Hindi (Devanagari), Hinglish (Roman script), Hinglish → English** — incl. phonetic hints & Hinglish/EN sharpening) + general `output_language` / `translateVerbatim`, `has_unexpected_devanagari` + `build_script_correction_prompt`, `build_stt_prompt(language, dictionary)` (deduped & 800-char capped), randomized nonce delimiters, 429 cooldown breaker, and 7-day 128-bit FNV-1a keyed `TemperatureCapabilityCache` (zero raw keys).
  - *Verified:* `cargo test -p yap-core --offline` — 63 passed, 0 failed (+9 new Phase 3 tests).
- [x] **3.2 Adversarial prompt-injection & sanitizer hardening (`crates/yap-core/src/transcript.rs`)**
  - *Scope:* 12-word `echoesPrompt` guard, `appearsToHaveExecutedInstruction` guard, `shouldDistrustEmptyCleanup` (`>= 60` chars), `<think>...</think>` stripping, quote stripping, exact `"EMPTY"` vs `"empty"`.
  - *Verified:* Adversarial English + Hindi/Hinglish prompt-injection suite (fence breakout, AI refusal, prompt-echo, 60-char empty-guard) passes 100% inside `yap-core` 63/63 tests.
- [x] **3.3 Cloud `GroqPostProcessor` & `GroqTranscriber` Phase 3 polish (`crates/yap-stt-cloud`)**
  - *Scope:* `Mutex<TemperatureCapabilityCache>` auto-omit & single 400 retry without `temperature`; one-shot Devanagari → Latin script-correction retry (`build_script_correction_prompt`, graceful fallback, `HindiDevanagari` passthrough); Whisper multipart `prompt` conditioning (`build_stt_prompt`, never logged) & `whisper-large-v3` `verbose_json` support; mock-server integration tests.
  - *Verified:* `cargo test -p yap-stt-cloud --offline` — 29 passed (16 `post_processor_tests` + 13 `transcriber_tests`), 0 failed.
- [x] **3.4 Wire Phase 3 features into `src-tauri`, Benchmark & Automated Independent Gate Review**
  - *Scope:* Shared `Arc<GroqPostProcessor>` (FNV-1a config/key fingerprint preserving cooldown & temperature caches across dictations); `effective_vibe_for_app`; Tray **Model** (`Whisper Turbo (Fast)` / `Whisper v3 (Max Accuracy)`), **Paste Again**, **Add Clipboard Word to Dictionary** (zero sensitive logging); CLI flags `--set-stt-model`, `--add-word`/`--list-words`/`--remove-word`, `--set-app-vibe`/`--clear-app-vibe`; appended Phase 3 60 s baseline to `BENCHMARKS.md`.
  - *Verified:* `cargo fmt --all -- --check` (exit 0), `cargo clippy --workspace --all-targets --offline -- -D warnings` (exit 0), `cargo test --workspace --offline` (**168 passed, 0 failed, 0 ignored**), `scripts\bench.ps1 -Idle -BinarySize` (60 s) — **Idle RAM: 4.329 MB avg / 4.391 MB peak (0 WebView2 procs)** `[PASS < 30 MB]`, **Idle CPU: 0.0000%** `[PASS < 0.5%]`, **Release `yap.exe`: 6.559 MB** `[PASS < 40 MB]`; independent verifier privacy/`reference/`/10 s benchmark spot-check PASSED (4.418 MB RAM, 0.0000% CPU).
- [x] **3.5 GATE (Manual): User verification of English, Hindi, Hinglish, Hinglish → English, Max Accuracy toggle, Personal Dictionary, Per-App Vibes, Prompt Injection & Indian Names Lexicon**
  - *Verified (user-approved on Windows 11):* User verified live dictation in Notepad & Chrome, requested and received the bundled **32,847-name Indian phonetic lexicon** (`crates/yap-core/data/indian_names.txt` + `yap_core::lexicon` lazily matching 0–8 phonetic candidates per clip with zero sensitive logging; verified **177/177 tests passing**, **4.43 MB idle RAM**, **0.00% idle CPU**, **6.95 MB release binary**), and approved advancing to Phase 4.

---

### Phase 4: Visual Directions Preview, Onboarding, Settings & Text-Only History UI
**Status:** complete
**Exit Gate:** User picks 1 of 3 browser previews first; friend completes 60-second setup without help; idle RAM `< 30 MB` holds after 10 Settings open/destroy cycles; independent review passed.

- [x] **4.1 Create 3 offline visual design directions (`ui/previews/`) & open in browser for user choice (MANDATORY BEFORE TAURI UI CODE)**
  - *Verified (user-approved):* Built all 3 offline previews (`ui/previews/{index.html,styles.css,app.js}`, zero CDNs, zero purple/holographic gradients); user inspected in browser and chose **Direction B (Warm Paper & Forest Pine) + Direction A typography (`EB Garamond` + `Inter`)**, minimal hairline layout with zero extra cards and restrained motion only.
- [x] **4.2 Scaffold `ui/` (Svelte `5.62.0` + Tailwind `4.3.5` + 6 locally bundled `.woff2` fonts) & Tauri v2 destroy-on-close window lifecycle (`src-tauri/src/windows.rs`)**
  - *Scope:* Applied chosen Warm Paper & Forest Pine palette + `EB Garamond` / `Inter` (6 local `.woff2` files in `ui/dist/fonts/`, 0 remote URLs, strict CSP); `WebviewWindowBuilder` lazy open + destroy-on-close (`window.destroy()`, NEVER `.hide()` or `prevent_close()`), `tauri.conf.json` `"windows": []`, Light/System/Dark theme switcher, keyboard nav (`Alt+Left/Right`), and `prefers-reduced-motion`.
  - *Verified:* `npm.cmd --prefix ui run check` (0 errors), `npm.cmd --prefix ui run build` (2.31 s), **31/31** IPC command parity (`ui/src/lib/api.ts` <-> `src-tauri/src/main.rs`), `cargo test --workspace --offline` (**182/182 passed**), `cargo clippy --workspace --all-targets --offline -- -D warnings` (0 warnings), `cargo fmt --all -- --check` (exit 0); release `yap.exe` **7.264 MB**, 15 s idle RAM **6.908 MB avg / 6.969 MB peak (0 WebView2 procs)**, **0.0000% CPU**.
- [x] **4.3 Implement 3-screen Onboarding flow (`--open-onboarding` + automatic first-run trigger)**
  - *Scope:* (1) **Test the mic** (mic picker + live ~30 fps RAM-only RMS meter), (2) **Press your talk key** (single-hook `begin_hotkey_capture` / presets, `Right Ctrl` default), (3) **Choose Cloud (paste Groq key + live `GET /models` check in Windows Credential Manager) or Offline (Phase 5 preview)** + interactive first-dictation box -> `complete_onboarding` destroys onboarding window to tray.
  - *Verified:* Built into `ui/dist/` & wired via `src-tauri/src/{windows,commands,main}.rs`; independent Phase 4.2–4.4 verifier gate PASSED.
- [x] **4.4 Implement `200px` left-sidebar Settings (`Talk`, `Vibe`, `Words`, `History`, `Privacy`; Advanced collapsed inside Privacy) + 31-command IPC backend + `crates/yap-storage`**
  - *Scope:* `200px` **GlideTabs** left sidebar (`Talk`, `Vibe`, `Words`, `History`, `Privacy`; **Advanced** disclosure collapsed by default inside Privacy), `OriginPopover` per-app vibe rules, `SquashToggle` 32,847-name Indian lexicon toggle, personal dictionary & Voice Snippets CRUD, toggleable SQLite FTS5 text-only History (**search, Paste Again, Undo**, delete single/all; zero audio), `ProgressButton` key validation & Delete Key (Credential Manager only, zero sensitive logs).
  - *Verified:* `cargo test --workspace --offline` (**182/182 passed** incl. `yap-app`: 18, `yap-storage`: 7), 0 sensitive log lines in `commands.rs`/`windows.rs`, independent verifier gate PASSED.
- [x] **4.5 GATE (Manual): User & friend test of Onboarding, Settings, and destroy-on-close WebView2 RAM drop**
  - *Verified (user-approved):* User tested the finalized Warm Paper & Forest Pine shell (Wispr Flow side panel, `Home`, `Insights`, `Dictionary`, `Snippets`, `Vibe`, `History`, `General`/`Privacy`, light row dividers, hover/interactive animations), confirmed it, and approved advancing to Phase 5.

---

### Phase 5: Offline Local STT (`sherpa-onnx`), Download Manager & 5-Min Idle Unload
**Status:** in_progress
**Exit Gate:** Dictation works with Wi-Fi off; worker exits after 5 min idle returning RAM `< 30 MB`; 50-clip EN/HI/Hinglish WER `<= Wispr Flow` logged in `BENCHMARKS.md`; independent review passed.

- [x] **5.1 Implement `crates/yap-stt-local` (`LocalTranscriber` IPC client + `yap-local-stt.exe` worker with `sherpa-onnx 2.0.4`)**
  - *Scope:* Isolated helper binary using shared `onnxruntime.dll` (`yap.exe` links zero ONNX crates); length-prefixed stdin/stdout binary pipe IPC (zero temp files, `zeroize_pcm_bytes`, redacted `Debug`, `CREATE_NO_WINDOW`); lazy-spawns on first offline clip; exits cleanly (`exit(0)`) after 5-minute idle timer (`--idle-timeout-secs`, default `300`).
  - *Verified:* `cargo test -p yap-stt-local --offline` (5 unit + 1 live lifecycle integration test passed in `2.98 s`), `cargo clippy -p yap-stt-local --bin yap-local-stt --features sherpa-runtime --offline -- -D warnings` (exit 0), `yap-local-stt.exe` release **0.268 MB** (`+ 4 DLLs = 23.744 MB`); `scripts\bench.ps1 -Unload` **PASS** (`spawned=True`, `auto_exit=True`, `code=0`, `3,727 ms`, `stray_workers=0`, `post_unload_ram=5.844 MB`).
- [x] **5.2 Build Model Download Manager with SHA-256 verification & resume/cancel**
  - *Scope:* Resumable HTTP `Range` downloader with streaming SHA-256 verification (deletes `.part` on mismatch), path-traversal/symlink-safe `.tar.bz2` extraction, atomic rename, `.installed.json` metadata, and delete support for 3 `sherpa-onnx` int8 models (`whisper-small-int8` ~265 MB MIT, `parakeet-tdt-0.6b-v3-int8` ~465 MB CC-BY-4.0, `nemotron-3.5-0.6b-560ms-int8` ~632 MB OpenMDW-1.1). Wired via 6 Tauri IPC commands (**44/44** parity with `ui/src/lib/api.ts`) into **Settings → Talk → Offline models** and **Onboarding → Offline**.
  - *Verified:* Unit tests in `yap_stt_local::download` (SHA-256 mismatch cleanup, valid verify/extract/delete, path-traversal rejection) pass; `npm.cmd --prefix ui run check` (0 errors) & `build` (4.31 s); `ui/dist/` audit (`font_count=6`, `external_asset_url_hits=0`, `forbidden_color_hits=0`).
- [x] **5.3 Implement automatic offline / rate-limit fallback**
  - *Scope:* Pure `should_fallback_to_local` policy in `crates/yap-core/src/pipeline.rs` + `src-tauri/src/pipeline.rs` wiring for `EngineMode::{Cloud, Local, AutoFallback}` (automatically routes to `LocalTranscriber` on network failure, timeout, 429, or 5xx when a local model is installed; skips cloud cleanup LLM when offline; drops audio immediately).
  - *Verified:* Full workspace tests **201/201 passed** (incl. Credential Manager outside sandbox), `cargo fmt --all -- --check` clean, `cargo clippy --workspace --all-targets --offline -- -D warnings` clean, `yap.exe` release **7.503 MB**, idle RAM **5.785 MB avg/peak (0 WebView2 procs)**, idle CPU **0.0000%**; `reference/` verified untouched.
- [ ] **5.4 Run 50-clip EN / HI / Hinglish WER benchmark vs Wispr Flow & Phase 5 Gate**
  - *RAM optimization pass completed (2026-12-26):* Fixed idle/active RAM across `yap.exe` and `yap-local-stt.exe` — zero-heap `indian_names_count()` + unloadable compact `RwLock<Option<IndianNameLexicon>>`, SQLite `cache_size = -512` + `mmap_size = 0` + `shrink_memory()`, `yap_win::trim_process_memory()`, ephemeral model-download HTTP client, added **Whisper Base (Low RAM, Recommended)** & **Whisper Tiny (Ultra-Light)**, selective int8-only `.tar.bz2` extraction (`spawn_blocking`), `--model-id` lookup, ONNX `num_threads = 2`, post-load & post-decode `trim_worker_memory()`, and automatic post-dictation/post-unload/post-WebView2-destroy reclaim hooks. Verified **205/205 tests passing**, `yap.exe` **7.530 MB** (combined uncompressed **31.273 MB**), idle RAM **4.516 MB** (`0` WebView2 procs, `0.0000%` CPU), `-Unload` **4.535 MB**, and `whisper-small-int8` Private WS `421.2 -> 0.8 MB` post-load / `767.8 -> 0.3 MB` post-decode (peak `787.7 -> 715.7 MB`).
  - *Ready:* `crates/yap-core/src/wer.rs` Unicode-aware Devanagari/Latin WER scorer + `yap.exe --score-wer <manifest.json>` + `scripts\bench.ps1 -Wer -WerManifest <path.json>` built & tested.
  - *Waiting on user:* Live re-test of optimized RAM behavior (incl. optional switch to Whisper Base/Tiny) + 50-clip EN/HI/Hinglish manifest JSON comparing Yap vs Wispr Flow.

---

### Phase 6: Power V2 (Edit Mode, Voice Routing, Opt-In UIA Context & Full `notype` Parity)
**Status:** in_progress
**Exit Gate:** V2 unit/integration tests pass; UIA context & original-field insertion verified OFF by default on fresh install; password fields blocked; independent review passed.

- [x] **6.1 Implement Edit Mode (`commandTransform`)**
  - *Scope:* Detect non-empty selection at hotkey down via `yap_win::capture_selected_text` (UIA `IUIAutomationTextPattern::GetSelection()` + Win32 `EM_GETSEL`/`WM_GETTEXT` fallback, capped at `8,000` chars, zeroized via `ZeroizingString`; hard-blocks `is_password_field`, `ES_PASSWORD`, UIA `CurrentIsPassword`, and `is_elevated`), build nonce-fenced `VOICE_COMMAND` + `SELECTED_TEXT` messages (`yap_core::prompts::build_edit_mode_messages`), run `GroqPostProcessor::transform_selection` (with 429 cooldown, `fallback_model`, `<think>` stripping, and prompt-echo guard), replace selection verbatim via `insert_with_original_field_option`, and leave original selection untouched on error/rejection (`"Edit Failed"`).
  - *Verified:* `yap-core` **89/89**, `yap-win` **46/46**, `yap-stt-cloud` **34/34** (21 `post_processor_tests` incl. 5 Edit Mode/context tests + 13 `transcriber_tests`), `yap-app` **21/21**; total **229/229** Rust workspace tests passing (incl. `lexicon.rs` parallel-test mutex fix).
- [x] **6.2 Port `VoiceRoutingCore` to `crates/yap-core/src/routing.rs` + Windows app routing**
  - *Scope:* Ported all 4 command forms (`leading_with_delimiter`, `leading_no_delimiter` 3..=1 longest-match, `wrapped`, `trailing`) + all 27 assertions from `reference/Tests/VoiceRoutingTests.swift` in pure Rust (`crates/yap-core/src/routing.rs`) with case-insensitive Windows executable aliases (`windowsterminal.exe`, `wt.exe`, `pwsh.exe`, `powershell.exe`, `cmd.exe`, `alacritty.exe`, `wezterm-gui.exe`, `code.exe`, `cursor.exe`, `chrome.exe`, `msedge.exe`, `brave.exe`, `firefox.exe`, `winword.exe`, `whatsapp.exe`, `discord.exe`, `slack.exe`, `notepad.exe`, `outlook.exe`, `olk.exe`); implemented `yap_win::routing_win` (`list_running_route_apps`, `activate_window_for_routing`, RFC 3986 `percent_encode_query`, `ShellExecuteW` `open_google_search`); wired into `src-tauri/src/pipeline.rs` bypassing LLM cleanup for terminals and re-enforcing password-field blocks after window activation.
  - *Verified:* `yap-core` **90/90** (all 27 ported routing assertions + Windows alias/terminal tests + closed-app/file launch safety tests), `yap-win` **47/47** (incl. `routing_win` tests), `yap-app` **21/21**.
  - *Extension (2026-12-26):* Added closed-app launching (Start Menu `.lnk` scan + built-in Windows apps/URIs via `ShellExecuteW`, zero `cmd.exe`/UAC), safe user folder & file opening (`Desktop`/`Downloads`/`Documents` only, `..` traversal & executable/script extensions blocked, zero path logging), and auto-launch + type routing for closed apps (`"Type in Notepad, buy milk"`). Release `yap.exe` **7.620 MB** (combined **31.363 MB**), idle RAM **4.520 MB**, idle CPU **0.0000%**, `-Unload` **4.555 MB**; **231/231** Rust workspace tests passing.
- [x] **6.3 Implement opt-in Original-Field Insertion & opt-in UI Automation Context (both OFF by default)**
  - *Scope:* Added `edit_mode_enabled` (default `true`), `voice_routing_enabled` (default `true`), `original_field_insertion_enabled` (default `false`), and `uia_context_enabled` (default `false`) across `AppConfig`, `update_power_settings` IPC (**45/45** parity with `ui/src/lib/api.ts`), and `PrivacyView.svelte` (Original-Field Insertion inside collapsed Advanced); implemented `yap_win::uia_context::capture_focused_uia_context` (240-char metadata summary only, redacted `Debug`, zero screenshots, hard-blocks password & elevated windows), `yap_core::prompts::is_context_failure_summary`/`usable_context_summary` stripping, and `WindowsTextInserter::insert_with_original_field_option` with sticky `Unverified` anti-double-paste guard and post-activation password/elevation re-check.
  - *Verified:* Independent Phase 6 verifier gate PASSED with **ZERO FINDINGS** — **229/229** Rust workspace tests (`yap-core`: 89, `yap-win`: 46, `yap-stt-cloud`: 34, `yap-audio`: 23, `yap-app`: 21, `yap-storage`: 9, `yap-stt-local`: 7), **45/45** IPC parity, `ui/dist/` offline audit clean (`font_count=6`, `0` external URLs, `0` purple hexes), `reference/` untouched; release `yap.exe` **7.587 MB** (combined uncompressed **31.330 MB**), idle RAM **4.473 MB** (`0` WebView2 procs), idle CPU **0.0000%**, `-Unload` **4.523 MB**.
- [ ] **6.4 Opt-in Realtime WebSocket Streaming + Optional Typewriter/Scratchpad Composer (Stretch)**
  - *Scope:* Opt-in 24 kHz RAM-only WSS streaming (`/v1/realtime` for OpenAI/custom endpoints) with automatic fallback to in-RAM WAV POST; optional destroy-on-close WebView2 Typewriter/Scratchpad composer window.
  - *Verify:* Unit tests for WSS fallback & zero idle WebView2 RAM after closing composer.
- [ ] **6.5 Phase 6 Gate & Independent Review**
  - *Automated gate PASSED (2026-12-26):* **229/229** workspace tests, **45/45** IPC parity, privacy/security audit clean, release `yap.exe` benchmarked and logged in `BENCHMARKS.md`.
  - *Waiting on user manual gate:* Live Edit Mode test in VS Code/Chrome/Word, Voice Routing test (`"type in Terminal, git status"` / `"search ... on Google"`), and Privacy tab check verifying Active Window Context & Original-Field Insertion are OFF by default (plus optional Phase 5.4 50-clip WER manifest).

---

### Phase 7: Ship (Security/Privacy Audit, Cloudflare Backend, `< 40 MB` Installer, CI/CD & Docs)
**Status:** in_progress (7.1–7.4 verified; awaiting fresh-user NSIS test & Cloudflare secrets deploy)
**Exit Gate:** Clean install on fresh Windows user account succeeds in `< 60 s`; all 7 hard targets reported green in `BENCHMARKS.md`; CI green; independent security & release review passed.

- [x] **7.1 Security & Privacy Audit**
  - *Scope:* Audited zero telemetry, RAM-only zeroized audio, zero sensitive log statements, Credential Manager key storage, prompt-injection tests, non-admin manifest, SHA-256 model verification, `reference/` untouched, plus full Cloudflare Workers backend (`backend/`) with backend-only `GROQ_API_KEY`, per-user revocable `yap_live_...` API keys (IDOR-safe, HMAC-SHA256 hashed), Google OAuth2 (PKCE S256 + RS256 JWKS), RBAC (`viewer`/`member`/`pro`/`admin` + last-admin guard), feature flags (`uia_context_opt_in` OFF by default), health/readiness probes, and GDPR `DELETE /auth/me`.
  - *Verify:* Documented in `SECURITY.md`; **5/5** backend tests green (`node --test backend/test/worker.test.mjs`).
- [x] **7.2 Package per-user NSIS configuration, Health CLI/IPC, Feature Flags & SemVer auto-updater**
  - *Scope:* Added `crates/yap-core/src/security.rs` (`UserRole`, `Permission`, `FeatureFlags`, `HealthReport`, `compare_release_version`), `--health` CLI flag, and `get_health_status` / `get_feature_flags` / `check_for_updates` IPC commands (**48/48** parity with `ui/src/lib/api.ts`); confirmed `src-tauri/tauri.conf.json` uses per-user `installMode: "currentUser"` with strict CSP and `"windows": []`.
- [x] **7.3 Add GitHub Actions CI/CD workflows**
  - *Scope:* Added `.github/workflows/ci.yml` (Rust fmt/clippy/test, UI check/build/CDN audit, backend tests), `.github/workflows/release.yml` (Windows NSIS build + `< 40 MB` `bench.ps1 -Installer` gate + SHA-256 checksums), and `.github/workflows/deploy-backend.yml` (Cloudflare Workers deploy).
- [x] **7.4 Write clean-room `README.md`, `LICENSE`, `SECURITY.md` & `ThirdPartyNotices.md`**
  - *Scope:* Verified `LICENSE` preserves verbatim MIT copyright lines for `Nishant Tiwari` and `Zach Latta`; wrote concise `README.md` with Notype credit, benchmarks, desktop & Cloudflare backend quickstart; wrote `ThirdPartyNotices.md` with OFL font, crate, and optional model notices; updated `.gitignore` to exclude `reference/`, `audio example/`, `temp design.md`, `ui/dist/`, and backend secrets/state.
- [ ] **7.5 Clean-Room Fresh Windows User Test & Final Release Gate**
  - *Pending user actions:* Close running `yap.exe` (PID `22180`) for local relink if testing locally; configure Cloudflare D1 `database_id` + 5 `wrangler secret put` secrets for live backend deploy; install NSIS `-setup.exe` from GitHub Release CI on a fresh Windows user account and run final 6-app manual verification matrix.
