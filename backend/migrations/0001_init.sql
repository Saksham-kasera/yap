-- Yap Cloudflare D1 Schema (Privacy by Design)
-- Zero audio bytes and zero transcripts are ever stored in D1.

CREATE TABLE IF NOT EXISTS users (
  id TEXT PRIMARY KEY,                        -- purpose: stable user identifier (UUID)
  google_sub TEXT UNIQUE NOT NULL,            -- purpose: verified Google OAuth subject ID
  email TEXT UNIQUE NOT NULL,                 -- purpose: account identity (retention: account lifetime)
  display_name TEXT NOT NULL,                 -- purpose: UI display
  role TEXT NOT NULL DEFAULT 'member'
    CHECK (role IN ('viewer', 'member', 'pro', 'admin')),
  disabled INTEGER NOT NULL DEFAULT 0,        -- 1 disables all sessions and API keys immediately
  created_at INTEGER NOT NULL,                -- unix epoch seconds
  last_login_at INTEGER NOT NULL              -- unix epoch seconds (retention: 90 days idle review)
);

CREATE TABLE IF NOT EXISTS api_keys (
  id TEXT PRIMARY KEY,                        -- purpose: key handle (UUID)
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  label TEXT NOT NULL,                        -- user-supplied display label
  key_prefix TEXT NOT NULL,                   -- non-secret prefix (e.g. yap_live_abcd1234)
  key_hash TEXT UNIQUE NOT NULL,              -- HMAC-SHA256(API_KEY_PEPPER, raw_key); plaintext never stored
  created_at INTEGER NOT NULL,
  last_used_at INTEGER,
  expires_at INTEGER,
  revoked_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_api_keys_user_id ON api_keys(user_id);

CREATE TABLE IF NOT EXISTS feature_flags (
  key TEXT PRIMARY KEY,
  enabled INTEGER NOT NULL DEFAULT 1,
  min_role TEXT NOT NULL DEFAULT 'viewer'
    CHECK (min_role IN ('viewer', 'member', 'pro', 'admin')),
  rollout_pct INTEGER NOT NULL DEFAULT 100
    CHECK (rollout_pct >= 0 AND rollout_pct <= 100),
  description TEXT NOT NULL DEFAULT '',
  updated_at INTEGER NOT NULL
);

-- Seed safe defaults. Privacy-sensitive opt-in flags ALWAYS default OFF (0).
INSERT OR IGNORE INTO feature_flags (key, enabled, min_role, rollout_pct, description, updated_at) VALUES
  ('cloud_proxy', 1, 'member', 100, 'Allows proxied Groq STT/LLM requests using per-user backend API keys', 1735200000),
  ('edit_mode', 1, 'pro', 100, 'Allows voice-guided rewrite of selected text', 1735200000),
  ('voice_routing', 1, 'member', 100, 'Allows voice commands to open/route to apps and safe files', 1735200000),
  ('offline_stt', 1, 'viewer', 100, 'Allows local sherpa-onnx offline speech models', 1735200000),
  ('hinglish_to_english', 1, 'member', 100, 'Allows Hinglish speech to English text cleanup', 1735200000),
  ('uia_context_opt_in', 0, 'pro', 100, 'Strictly OFF by default; permits user-consented UIA metadata hint', 1735200000),
  ('auto_update_check', 1, 'viewer', 100, 'Allows on-demand SemVer release checks', 1735200000);

CREATE TABLE IF NOT EXISTS audit_logs (
  id TEXT PRIMARY KEY,                        -- retention: metadata only, never transcripts/keys
  actor_user_id TEXT,
  action TEXT NOT NULL,
  target_type TEXT NOT NULL,
  target_id TEXT,
  status TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_audit_logs_created_at ON audit_logs(created_at DESC);
