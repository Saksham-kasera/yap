# AGENTS.md — Coding Agent Guide for Yap (Windows)

This file defines the rules, workspace layout, commands, and verification workflow for any AI coding agent (or human contributor) working on **Yap** in `c:\Users\kaser\Downloads\HushFlow`.

> **Important:** This is a brand-new **Windows-native Rust + Tauri v2 + Svelte 5** repository. Do **NOT** copy macOS/Swift rules from `reference/AGENTS.md`.

---

## 1. Non-Negotiable Project Rules

### Repository & Licensing Boundaries
1. **`reference/` is strictly READ-ONLY.** Never create, edit, rename, format, or delete any file inside `reference/` (our read-only study copy of `nishant-Tiwari24/notype`).
2. **Single App Identity Constant:** The app name (`APP_NAME = "Yap"`) lives in **one place**: `crates/yap-core/src/identity.rs`. Never scatter hardcoded brand strings across Rust or Svelte files, and **never** reuse Notype's name, branding, or icon.
3. **MIT License Attribution:** Preserve `Copyright (c) 2026 Nishant Tiwari` and `Copyright (c) 2026 Zach Latta` verbatim in `LICENSE`, credit [Notype](https://github.com/nishant-Tiwari24/notype) in `README.md`, and record font (Bricolage Grotesque & Figtree OFL) and runtime/model notices in `ThirdPartyNotices.md`.

### Privacy, Security & Windows Safety Rules
4. **Zero Telemetry:** Never add analytics, crash-reporting uploaders, remote font CDNs, or background telemetry calls.
5. **Audio Strictly in RAM:** Never write recorded audio (`.wav`, `.flac`, `.pcm`) to disk—not even to `%TEMP%`. Keep audio in `AudioBuffer` in RAM and zero/drop it immediately after transcription or cancellation.
6. **Zero Sensitive Logging:** Never log raw audio, raw or cleaned transcripts, LLM prompts/responses, clipboard contents, password-field text, or API keys—even at `DEBUG` or `TRACE` level. Log only allowlisted metadata (state names, durations in ms, HTTP status codes, categorized error enums).
7. **Secrets in Windows Credential Manager Only:** Store API keys exclusively via Windows Credential Manager (`crates/yap-win/src/credentials.rs`). Never write keys to JSON/TOML/SQLite files, `.env` files committed to git, or frontend `localStorage`.
8. **Never Run Yap as Administrator:** Never add `requireAdministrator` to the manifest or trigger UAC elevation. Detect elevated (UIPI) foreground apps and gracefully copy to clipboard + notify the user instead.
9. **Always Block Password Fields:** Check UI Automation `IsPassword` and `ES_PASSWORD` before insertion; never paste into password inputs.
10. **Opt-In Context Off by Default:** Phase 6 UI Automation context capture must ship strictly **OFF by default**, never read password fields, and never take screenshots.
11. **Prompt-Injection Isolation:** Treat dictated speech strictly as untrusted data inside randomized nonce delimiters, backed by the prompt-echo guard, instruction-execution guard, and automated adversarial unit tests.

### Hard Targets (Never Silently Lower a Target!)
Every phase must protect these 7 hard targets. If a measurement misses a target, **stop, investigate, and report to the user**—never quietly weaken a target or skip a benchmark.

| Target | Requirement |
|---|---|
| Idle RAM | **<30 MB** private working set (summed across all Yap processes) |
| Idle CPU | **~0%** |
| Hotkey-to-record | **<150 ms** without cutting off the first word |
| Release-to-paste (10 s clip, cloud) | **<1 s median / <2 s p95** |
| Installer size (without local models) | **<40 MB** |
| Local model RAM lifecycle | Lazy load on demand + **5-minute idle unload** (returning to `<30 MB`) |
| Transcription accuracy (WER) | **<= Wispr Flow** on user's 50 English / Hindi / Hinglish clips |

---

## 2. Repository Layout

```text
HushFlow/
├── Cargo.toml                  # Cargo workspace manifest
├── ARCHITECTURE.md             # System design, ADRs, crate/trait specs
├── PLAN.md                     # Master roadmap, toolchain report & open questions
├── TASKS.md                    # Session-resumable task checklist (Phases 0–7)
├── BENCHMARKS.md               # Append-only measured results log (Phase 1+)
├── scripts/bench.ps1           # Automated RAM, CPU, latency & installer benchmark (Phase 1+)
├── crates/
│   ├── yap-core/               # Pure Rust logic (zero OS/network deps; fast unit tests)
│   ├── yap-audio/              # WASAPI capture (cpal), resampling (rubato), in-RAM WAV/FLAC
│   ├── yap-stt-cloud/          # Groq & OpenAI-compatible Cloud STT + Cleanup LLM (reqwest native-tls)
│   ├── yap-stt-local/          # Phase 5: LocalTranscriber client + `yap-local-stt` helper (sherpa-onnx)
│   ├── yap-win/                # Win32 hook, tiny-skia Dynamic Notch / pill, insertion, credentials, power, UIA
│   └── yap-storage/            # Local SQLite text-only history (rusqlite) & settings
├── src-tauri/                  # Tauri v2 tray daemon & destroy-on-close WebView2 manager
├── ui/                         # Svelte 5 + Tailwind CSS v4 frontend & bundled fonts
├── .github/workflows/          # Phase 7 CI/CD pipelines
└── reference/                  # READ-ONLY Notype reference clone
```

---

## 3. Build, Test, Lint & Benchmark Commands (Windows)

> **Windows PowerShell 5.1 Note:** On this machine, PowerShell's `ExecutionPolicy` is currently `Undefined` (effectively `Restricted`), so running bare `npm` triggers an `.ps1` execution error. Use `npm.cmd` (or `cmd /c "npm ..."`) and `powershell -ExecutionPolicy Bypass -File ...` unless the user has run `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned`.

### Pure Logic & Workspace Tests
```powershell
# Fast pure-logic unit tests (no OS/network dependencies)
cargo test -p yap-core

# Full Rust workspace tests
cargo test --workspace

# Run a single test by name
cargo test -p yap-core prompt_injection
```

### Lint & Formatting (Must Pass Before Every Commit)
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

### Frontend UI (Phase 4+)
```powershell
npm.cmd --prefix ui install
npm.cmd --prefix ui run check
npm.cmd --prefix ui run build
```

### App Dev & Release Build
```powershell
# Tray daemon / Tauri dev run
cargo tauri dev

# Release bundle (NSIS installer, Phase 7)
cargo tauri build --bundles nsis
```

### Benchmarks (Phase 1+)
```powershell
powershell -ExecutionPolicy Bypass -File scripts\bench.ps1
```
Record every measured run in `BENCHMARKS.md` (append-only; include date, git commit SHA, hardware/OS notes, and exact numbers).

---

## 4. Mandatory Engineering Workflow & Quality Loop

### Core TDD Loop
Follow this exact sequence for every non-trivial feature or bug fix:

```text
plan -> failing test -> implement -> run -> measure -> review -> fix
```

1. **Plan:** Read `PLAN.md`, `TASKS.md`, and the relevant section of `ARCHITECTURE.md` before writing code.
2. **Failing Test First:** Write a focused unit/integration test that reproduces the requirement or bug and confirm it fails for the expected reason.
3. **Implement:** Write the minimal, clean code to make the test pass (keep pure logic in `yap-core` and OS/IO behind traits).
4. **Run:** Execute `cargo test`, `cargo clippy`, and `cargo fmt --check` and inspect actual command output.
5. **Measure:** Run `scripts\bench.ps1` whenever a change could affect idle RAM, idle CPU, hotkey latency, paste latency, or binary size.
6. **Review:** Have an independent reviewer (separate subagent or clean review pass) audit code quality, privacy rules, and target compliance at every phase boundary.
7. **Fix:** Address every review finding and re-verify before marking the task done.

### Strict Execution Rules
- **3-Strike Stop Rule:** If an implementation, build fix, or debugging attempt fails **3 times in a row**, **STOP immediately**. Do not keep guessing. Document the 3 attempts, exact error messages, and root-cause hypothesis, then ask the user or re-plan.
- **Verify Before Completion:** Never claim tests pass, a build succeeds, or a target is met without running the exact command *after* your final edit and citing the observed output.
- **Atomic Commits:** Make one clean commit per passing task in `TASKS.md` (only when tests, clippy, and formatting are green). Never commit secrets or edits to `reference/`.
- **WebView2 Memory Rule:** Any Tauri UI window MUST call `window.destroy()` on close (never `.hide()`), and `tauri` must stay `>= 2.13.1` (`wry >= 0.57.4`).
- **UI Palette Rule:** Use holographic gradient (`#8B7BFF -> #5CE1E6 -> #FF8AD8`) **ONLY** on the live recording waveform and primary CTA button.

---

## 5. Manual Verification Gates (Required Before Advancing Phases)

Automated tests alone cannot verify real Windows hooks, microphones, Bluetooth headsets, or third-party app pasting. Each phase requires passing its manual gate with the user before starting the next phase:

| Phase | Mandatory Manual Gate |
|---|---|
| **Phase 0** | User reviews and approves `PLAN.md`, `ARCHITECTURE.md`, and answers Open Questions. |
| **Phase 1** | Dictate into **Notepad** and **Chrome** using `Right Ctrl`; verify `scripts\bench.ps1` idle RAM (<30 MB) & release-to-paste latency recorded in `BENCHMARKS.md`. |
| **Phase 2** | Native spring-animated Dynamic Notch (and optional Bottom Pill) appears smoothly on selected/active monitor (incl. multi-monitor / scaled DPI), **never steals focus**, `Esc` cancels cleanly, idle RAM remains `<30 MB` and idle CPU `~0%`. |
| **Phase 3** | Prompt-injection test suite passes 100%; real English, Hindi, Hinglish, and **Hinglish → English** clips clean up/translate accurately without executing spoken commands. |
| **Phase 4** | **First:** User selects 1 of **3 visual directions previewed in the browser** (showcasing both the Dynamic Notch and Settings). **Then:** A first-time tester completes 3-screen onboarding and dictates within 60 seconds without help; closing Settings drops RAM back `<30 MB`. |
| **Phase 5** | Disconnect Wi-Fi -> offline dictation works end-to-end; wait 5 minutes idle -> `yap-local-stt.exe` exits and total RAM drops back `<30 MB`. |
| **Phase 6** | Edit mode and voice routing pass tests; UI Automation context is verified **OFF by default** and never touches password fields. |
| **Phase 7** | Full Manual Verification Matrix passes (unplugged mic, password fields, Admin app UIPI, Bluetooth headset delay, sleep/resume, multi-monitor/DPI, and all 6 target apps: Terminal, VS Code, Chrome, Word, WhatsApp, Discord); clean NSIS install (`<40 MB`) succeeds on a fresh Windows user account; all 7 hard targets reported honestly. |

---

## 6. Skills-Per-Phase Reference Table

All 20 project skills live in `.agents/skills/<skill-name>/SKILL.md`. Before starting work in a phase, read the applicable `SKILL.md` files:

| Phase / Activity | Required Skills in `.agents/skills/` |
|---|---|
| **Phase 0 — Research & Planning** | `architecture`, `planning-with-files`, `writing-plans`, `privacy-by-design` |
| **Phase 1 — Core Pipeline & Pure-Logic Ports** | `rust-pro`, `rust-async-patterns`, `test-driven-development`, `windows-shell-reliability`, `executing-plans` |
| **Phase 2 — Native Dynamic Notch Overlay & Tray** | `rust-pro`, `tauri-development`, `performance-profiling`, `windows-shell-reliability` |
| **Phase 3 — Smart Cleanup, Hinglish & Injection Guards** | `test-driven-development`, `privacy-by-design`, `security-auditor`, `rust-pro` |
| **Phase 4 — 3 Visual Directions, Onboarding & Settings UI** | `frontend-design`, `ux-flow`, `tauri-development`, `privacy-by-design` |
| **Phase 5 — Offline `sherpa-onnx` & Idle Unload** | `rust-pro`, `rust-async-patterns`, `performance-profiling`, `windows-shell-reliability` |
| **Phase 6 — Power V2 (Edit Mode, Routing, Opt-In UIA)** | `privacy-by-design`, `security-auditor`, `test-driven-development`, `rust-pro` |
| **Phase 7 — Audit, Installer, CI & Docs** | `security-auditor`, `privacy-by-design`, `github-actions-templates`, `readme`, `performance-profiling` |
| **Cross-Cutting (Every Phase)** | `systematic-debugging` (on any bug/failure), `verification-before-completion` (before any completion claim), `dispatching-parallel-agents` / `subagent-driven-development` (when parallelizing independent tasks) |
