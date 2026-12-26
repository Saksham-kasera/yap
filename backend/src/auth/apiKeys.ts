import { constantTimeEqual, hmacSha256Hex, randomBase64Url, recordAudit } from "../security.ts";
import type { ApiKeyRecord, AuthPrincipal, PublicApiKeyDto, UserRecord, WorkerEnv } from "../types.ts";

export const API_KEY_PREFIX = "yap_live_";

export interface GeneratedApiKey {
  plaintext: string;
  keyPrefix: string;
  keyHash: string;
}

/** Generates a per-user API key. Only `keyHash` is persisted; `plaintext` is returned ONCE. */
export async function generateApiKey(pepper: string): Promise<GeneratedApiKey> {
  const secretPart = randomBase64Url(32);
  const plaintext = `${API_KEY_PREFIX}${secretPart}`;
  const keyPrefix = `${API_KEY_PREFIX}${secretPart.slice(0, 8)}`;
  const keyHash = await hmacSha256Hex(pepper, plaintext);
  return { plaintext, keyPrefix, keyHash };
}

export async function createUserApiKey(
  env: WorkerEnv,
  principal: AuthPrincipal,
  label: string,
  expiresInDays: number | null,
  nowSecs: number,
): Promise<{ key: string; record: PublicApiKeyDto }> {
  const cleanLabel = label.trim().slice(0, 64) || "Default Key";
  const generated = await generateApiKey(env.API_KEY_PEPPER);
  const id = crypto.randomUUID();
  const expiresAt =
    typeof expiresInDays === "number" && expiresInDays > 0 && expiresInDays <= 365
      ? nowSecs + Math.floor(expiresInDays) * 86_400
      : null;

  await env.DB.prepare(
    "INSERT INTO api_keys (id, user_id, label, key_prefix, key_hash, created_at, last_used_at, expires_at, revoked_at) VALUES (?, ?, ?, ?, ?, ?, NULL, ?, NULL)",
  )
    .bind(id, principal.userId, cleanLabel, generated.keyPrefix, generated.keyHash, nowSecs, expiresAt)
    .run();

  await recordAudit(env, principal.userId, "api_key.create", "api_key", id, "ok", nowSecs);

  return {
    key: generated.plaintext,
    record: {
      id,
      label: cleanLabel,
      key_prefix: generated.keyPrefix,
      created_at: nowSecs,
      last_used_at: null,
      expires_at: expiresAt,
      revoked_at: null,
    },
  };
}

/** IDOR-safe listing: strictly scoped to `principal.userId` and omits `key_hash`. */
export async function listUserApiKeys(env: WorkerEnv, principal: AuthPrincipal): Promise<PublicApiKeyDto[]> {
  const result = await env.DB.prepare(
    "SELECT id, label, key_prefix, created_at, last_used_at, expires_at, revoked_at FROM api_keys WHERE user_id = ? ORDER BY created_at DESC",
  )
    .bind(principal.userId)
    .all<PublicApiKeyDto>();
  return result.results;
}

/** IDOR-safe revocation: requires BOTH `id` AND `user_id = principal.userId`. */
export async function revokeUserApiKey(
  env: WorkerEnv,
  principal: AuthPrincipal,
  keyId: string,
  nowSecs: number,
): Promise<boolean> {
  const res = await env.DB.prepare(
    "UPDATE api_keys SET revoked_at = ? WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
  )
    .bind(nowSecs, keyId, principal.userId)
    .run();
  const changed = (res.meta?.changes ?? 0) > 0;
  await recordAudit(
    env,
    principal.userId,
    "api_key.revoke",
    "api_key",
    keyId,
    changed ? "ok" : "denied",
    nowSecs,
  );
  return changed;
}

export function extractBearerToken(request: Request): string | null {
  const header = request.headers.get("Authorization");
  if (!header) return null;
  const match = /^Bearer\s+(\S+)$/i.exec(header.trim());
  return match ? match[1] : null;
}

/**
 * Authenticates a `yap_live_...` API key using HMAC-SHA256 + constant-time digest comparison.
 * Rejects revoked, expired, or disabled-user keys.
 */
export async function authenticateApiKey(
  request: Request,
  env: WorkerEnv,
  nowSecs: number,
): Promise<AuthPrincipal | null> {
  if (!env.API_KEY_PEPPER) return null;
  const rawKey = extractBearerToken(request);
  if (!rawKey || !rawKey.startsWith(API_KEY_PREFIX)) return null;

  const candidateHash = await hmacSha256Hex(env.API_KEY_PEPPER, rawKey);
  const keyRow = await env.DB.prepare(
    "SELECT id, user_id, label, key_prefix, key_hash, created_at, last_used_at, expires_at, revoked_at FROM api_keys WHERE key_hash = ?",
  )
    .bind(candidateHash)
    .first<ApiKeyRecord>();
  if (!keyRow) return null;

  const hashMatches = await constantTimeEqual(candidateHash, keyRow.key_hash);
  if (!hashMatches) return null;
  if (keyRow.revoked_at !== null) return null;
  if (keyRow.expires_at !== null && keyRow.expires_at <= nowSecs) return null;

  const user = await env.DB.prepare(
    "SELECT id, google_sub, email, display_name, role, disabled, created_at, last_login_at FROM users WHERE id = ?",
  )
    .bind(keyRow.user_id)
    .first<UserRecord>();
  if (!user || user.disabled !== 0) return null;

  return {
    userId: user.id,
    email: user.email,
    displayName: user.display_name,
    role: user.role,
    authMethod: "api_key",
    apiKeyId: keyRow.id,
  };
}
