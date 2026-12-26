# Security Policy & Phase 7 Audit Summary

## Supported Architecture

Yap follows **defense-in-depth** across both the Windows desktop client and the optional Cloudflare Workers backend.

## Desktop Client Security Checklist (Phase 7.1 — Verified)

| Control | Implementation | Status |
|---|---|---|
| Zero telemetry / remote CDNs | No analytics SDKs, no crash uploaders, 6 local bundled `.woff2` fonts | PASS |
| Audio strictly in RAM | `AudioBuffer` + `CaptureBuffer` zeroized on `Drop`; zero `.wav`/`.pcm`/`.flac` temp files | PASS |
| Zero sensitive logging | Logs allowlist metadata only (`open_ms`, `stt_ms`, `outcome`, error enum) | PASS |
| Local secrets storage | Windows Credential Manager only (`yap_win::credentials`); zero keys in JSON/SQLite/localStorage | PASS |
| Non-Administrator execution | Per-user NSIS (`installMode: "currentUser"`); UIPI elevated apps copy to clipboard instead of injecting | PASS |
| Password-field hard block | Win32 `ES_PASSWORD` + UIA `CurrentIsPassword` block paste and selection capture | PASS |
| Prompt-injection isolation | Randomized nonce delimiters, prompt-echo & instruction-execution guards, adversarial test suite | PASS |
| Opt-in UIA context OFF by default | `uia_context_enabled: false`, `original_field_insertion_enabled: false`, zero screenshots | PASS |
| Safe voice file/app launching | `%USERPROFILE%` only, `..` traversal & executable/script extensions blocked, zero `cmd.exe` | PASS |
| Offline model integrity | Resumable download with SHA-256 verification and selective `int8` extraction | PASS |
| Destroy-on-close WebView2 | Settings/Onboarding windows call `destroy()` on close; `0` WebView2 processes at idle | PASS |
| Strict CSP | `default-src 'self'; font-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:` | PASS |

## Cloudflare Workers Backend Security Checklist (`backend/`)

| Control | Implementation | Status |
|---|---|---|
| Backend-only upstream API key | `env.GROQ_API_KEY` injected via `wrangler secret put`; never returned to clients or in git | PASS |
| Per-user API keys | Each user mints `yap_live_<32-byte>` keys; HMAC-SHA256 hashed with `API_KEY_PEPPER`, plaintext shown once | PASS |
| IDOR protection | `listUserApiKeys` / `revokeUserApiKey` enforce `WHERE user_id = ?` | PASS |
| Constant-time verification | SHA-256 digest + `crypto.subtle.timingSafeEqual` (portable constant-time XOR fallback) | PASS |
| Google OAuth2 (PKCE + OIDC) | S256 PKCE, signed `HttpOnly` state cookie, RS256 JWKS signature + `iss`/`aud`/`exp`/`nonce`/`email_verified` | PASS |
| RBAC least privilege | `viewer` < `member` (default) < `pro` < `admin`, plus last-admin demotion protection | PASS |
| Feature flags & kill-switches | D1-backed flags with `min_role` & deterministic SHA-256 rollout; `uia_context_opt_in` defaults OFF (`0`) | PASS |
| Health & readiness probes | `GET /health`, `GET /healthz`, `GET /ready` (D1 + secret-presence booleans, zero secret values) | PASS |
| Streaming proxy & size caps | Zero request/response body buffering; `25 MiB` audio / `128 KiB` JSON limits | PASS |
| Security headers & CORS | CSP, `nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, HSTS, origin allowlist | PASS |
| GDPR account deletion | `DELETE /auth/me` removes user and cascades API keys | PASS |
| Audit trail | Metadata-only `audit_logs` (zero transcripts, audio, or keys) | PASS |

## Residual Notes / Required Operator Setup

Before deploying `backend/` to production Cloudflare:
1. Create a D1 database (`wrangler d1 create yap-prod`), paste its `database_id` into `backend/wrangler.jsonc`, and run `npm run migrate:remote`.
2. Set all 5 secrets via `wrangler secret put`: `GROQ_API_KEY`, `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `SESSION_SIGNING_SECRET`, `API_KEY_PEPPER`.
3. Set `GOOGLE_REDIRECT_URI`, `CORS_ALLOWED_ORIGINS`, and `ADMIN_BOOTSTRAP_EMAILS` in `backend/wrangler.jsonc`.
