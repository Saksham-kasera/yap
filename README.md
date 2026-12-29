# Yap

A fast, lightweight, privacy-first **cross-platform (Windows & macOS) voice dictation app** built with **Rust**, **Tauri v2**, **Svelte 5**, and an optional **Cloudflare Workers** security backend.

Hold a key, speak in English, Hindi, or Hinglish in any app, release — and clean, punctuated text appears at your cursor.

> [!NOTE]
> Yap is a clean-room Windows reimagining inspired by [Notype](https://github.com/nishant-Tiwari24/notype) by Nishant Tiwari and Zach Latta. Their MIT copyright notices are preserved verbatim in `LICENSE`.

## Highlights

- **Tiny footprint:** **4.52 MB** idle private working set, **0.0000%** idle CPU, **0** WebView2 processes when Settings is closed.
- **Native Dynamic Notch:** Per-Monitor V2 DPI, `tiny-skia` + `UpdateLayeredWindow`, never steals focus, silent dictation.
- **English, Hindi & Hinglish → English:** Smart cleanup removes fillers, handles self-corrections, preserves a **32,847-name** Indian phonetic lexicon, and isolates dictated speech against prompt injection.
- **Offline mode (`sherpa-onnx`):** Optional lazy-loaded `int8` Whisper/Parakeet/Nemotron helper (`yap-local-stt.exe`) that unloads automatically after 5 idle minutes.
- **Power features:** Edit Mode (highlight + *"make this shorter"*), Voice Routing (*"Open Chrome"*, *"Open Downloads"*, *"Type in Notepad, buy milk"*), voice snippets, personal dictionary, and local text-only history.
- **Production security backend (`backend/`):** Optional Cloudflare Workers + D1 service with Google OAuth2 (PKCE + RS256 JWKS), backend-only `GROQ_API_KEY`, per-user revocable `yap_live_...` API keys, RBAC (`viewer`/`member`/`pro`/`admin`), feature flags, health/readiness probes, and audit logging.

## Measured Benchmarks (Windows 11)

| Target | Requirement | Measured (`BENCHMARKS.md`) |
|---|---|---|
| Idle RAM (Settings closed) | `< 30.0 MB` | **4.520 MB** (`0` WebView2 procs) |
| Idle CPU | `~0%` | **0.0000%** |
| Uncompressed app + offline helper + DLLs | `< 40.0 MB` installer | **31.363 MB** (NSIS compressed even smaller) |
| Local worker idle unload | Returns `< 30.0 MB` | **4.555 MB** post-unload |
| Cloud release-to-paste (15 live clips) | `< 1 s` med / `< 2 s` p95 | `1136 ms` med / `1584 ms` p95 |

## Quick Start (Desktop)

1. **Prerequisites:** Rust (MSVC toolchain), Node.js 22+, WebView2 Runtime (pre-installed on Windows 11).
2. **Build UI:**
   ```powershell
   npm.cmd --prefix ui install
   npm.cmd --prefix ui run build
   ```
3. **Run tests:**
   ```powershell
   cargo test --workspace
   ```
4. **Build release binary:**
   ```powershell
   cargo build --release -p yap-app
   ```
5. **Run from a normal (non-Administrator) terminal:**
   ```powershell
   .\target\release\yap.exe
   ```
6. **Health check:**
   ```powershell
   .\target\release\yap.exe --health
   ```

## macOS Support (macOS 13+ Apple Silicon)

Yap includes a native macOS crate (`crates/yap-mac`) using `CGEventTap`, `AXUIElement`, **macOS Keychain**, `NSPasteboard`, `NSWorkspace`, and a non-activating `NSPanel` Dynamic Island overlay (rendered with `tiny-skia` + `CoreText` SF Pro — zero `WKWebView` at idle).

- **Default talk key on macOS:** `Right Option` (changeable to `Right Control`, `Right Shift`, `F5`, `Ctrl+Space`, or custom keys).
- **Menu-bar-only daemon:** Launches as an accessory app (`LSUIElement`), so no Dock icon appears when Settings is closed.
- **Required macOS permissions:** Grant **Microphone**, **Accessibility** (for `Cmd+V` insertion & Edit Mode), and **Input Monitoring** (for global hotkeys) in **System Settings → Privacy & Security**. Yap's onboarding wizard and `Talk` tab include one-click links.
- **Installer & CI builds:** Native `.dmg` packages and `macos-latest` test runs are built automatically via `.github/workflows/ci.yml` and `.github/workflows/release.yml`. On a Mac, run:
  ```bash
  npm --prefix ui install && npm --prefix ui run build
  cargo test --workspace
  ```

## Cloudflare Workers Backend (`backend/`)

The optional backend keeps provider API keys (`GROQ_API_KEY`) strictly server-side, authenticates users via **Google OAuth2 (PKCE S256 + RS256 JWKS)**, lets every user mint/revoke their own `yap_live_...` API keys, and enforces **RBAC** and **feature flags**.

```powershell
# Run backend security, OAuth, RBAC, IDOR, and feature-flag tests
node --test backend/test/worker.test.mjs

# Deploy (after configuring D1 database_id in backend/wrangler.jsonc)
cd backend
wrangler secret put GROQ_API_KEY
wrangler secret put GOOGLE_CLIENT_ID
wrangler secret put GOOGLE_CLIENT_SECRET
wrangler secret put SESSION_SIGNING_SECRET
wrangler secret put API_KEY_PEPPER
npm run migrate:remote
npm run deploy
```

### Key Endpoints

| Endpoint | Auth | Purpose |
|---|---|---|
| `GET /health`, `GET /healthz` | Public | Liveness probe |
| `GET /ready` | Public | Readiness probe (D1 + secret presence, zero values) |
| `GET /auth/google/start` / `callback` | Public | Google OAuth2 sign-in (PKCE + RS256 verification) |
| `GET /auth/me`, `DELETE /auth/me` | Session / Key | Profile & GDPR account erasure |
| `GET/POST /v1/keys`, `DELETE /v1/keys/:id` | `member+` | Per-user API key management (IDOR-safe) |
| `GET /v1/flags` | Public / Auth | Role & rollout evaluated feature flags |
| `PUT /v1/admin/flags/:key` | `admin` | Update feature flag / kill-switch |
| `GET /v1/admin/users`, `PATCH /v1/admin/users/:id/role` | `admin` | Manage RBAC roles (last-admin protected) |
| `GET /v1/admin/audit` | `admin` | Metadata-only audit log |
| `POST /v1/audio/transcriptions`, `POST /v1/chat/completions` | `yap_live_` Key (`member+`) | Streaming proxy with server-side `GROQ_API_KEY` |

## Security

See `SECURITY.md` for the full Phase 7 desktop and backend security checklist. Audio stays strictly in RAM, API keys are stored only in Windows Credential Manager (or Cloudflare Worker secrets), password fields and elevated Admin apps are never injected into, and opt-in UI Automation context is strictly OFF by default.
