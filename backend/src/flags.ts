import { isValidRole, roleRank } from "./rbac.ts";
import { recordAudit, sha256Bytes } from "./security.ts";
import type { AuthPrincipal, FeatureFlagRow, UserRole, WorkerEnv } from "./types.ts";

/** Deterministic 0..99 rollout bucket derived from SHA-256(flagKey:subject). */
export async function rolloutBucket(flagKey: string, subject: string): Promise<number> {
  const digest = await sha256Bytes(`${flagKey}:${subject}`);
  const value = (digest[0] << 8) | digest[1];
  return value % 100;
}

export async function isFlagEnabledForPrincipal(
  env: WorkerEnv,
  key: string,
  principal: AuthPrincipal | null,
): Promise<boolean> {
  const row = await env.DB.prepare(
    "SELECT key, enabled, min_role, rollout_pct, description, updated_at FROM feature_flags WHERE key = ?",
  )
    .bind(key)
    .first<FeatureFlagRow>();
  if (!row || row.enabled !== 1) return false;

  const effectiveRole: UserRole = principal?.role ?? "viewer";
  if (roleRank(effectiveRole) < roleRank(row.min_role)) return false;

  if (row.rollout_pct >= 100) return true;
  if (row.rollout_pct <= 0) return false;
  if (!principal) return false;
  const bucket = await rolloutBucket(row.key, principal.userId);
  return bucket < row.rollout_pct;
}

export async function evaluateFlags(
  env: WorkerEnv,
  principal: AuthPrincipal | null,
): Promise<Record<string, boolean>> {
  const result = await env.DB.prepare(
    "SELECT key, enabled, min_role, rollout_pct, description, updated_at FROM feature_flags ORDER BY key ASC",
  ).all<FeatureFlagRow>();

  const effectiveRole: UserRole = principal?.role ?? "viewer";
  const out: Record<string, boolean> = {};

  for (const row of result.results) {
    if (row.enabled !== 1 || roleRank(effectiveRole) < roleRank(row.min_role)) {
      out[row.key] = false;
      continue;
    }
    if (row.rollout_pct >= 100) {
      out[row.key] = true;
    } else if (row.rollout_pct <= 0 || !principal) {
      out[row.key] = false;
    } else {
      out[row.key] = (await rolloutBucket(row.key, principal.userId)) < row.rollout_pct;
    }
  }
  return out;
}

export interface FeatureFlagPatch {
  enabled?: boolean;
  min_role?: UserRole;
  rollout_pct?: number;
  description?: string;
}

export async function updateFeatureFlag(
  env: WorkerEnv,
  actor: AuthPrincipal,
  key: string,
  patch: FeatureFlagPatch,
  nowSecs: number,
): Promise<{ ok: true; flag: FeatureFlagRow } | { ok: false; status: number; message: string }> {
  const cleanKey = key.trim();
  if (!/^[a-z0-9_]{2,64}$/.test(cleanKey)) {
    return { ok: false, status: 400, message: "Invalid feature flag key." };
  }

  const existing = await env.DB.prepare(
    "SELECT key, enabled, min_role, rollout_pct, description, updated_at FROM feature_flags WHERE key = ?",
  )
    .bind(cleanKey)
    .first<FeatureFlagRow>();

  const nextEnabled = patch.enabled !== undefined ? (patch.enabled ? 1 : 0) : (existing?.enabled ?? 0);
  const nextRole: UserRole =
    patch.min_role !== undefined
      ? isValidRole(patch.min_role)
        ? patch.min_role
        : "admin"
      : (existing?.min_role ?? "admin");
  if (patch.min_role !== undefined && !isValidRole(patch.min_role)) {
    return { ok: false, status: 400, message: "Invalid min_role value." };
  }
  const nextRollout = patch.rollout_pct !== undefined ? patch.rollout_pct : (existing?.rollout_pct ?? 100);
  if (!Number.isInteger(nextRollout) || nextRollout < 0 || nextRollout > 100) {
    return { ok: false, status: 400, message: "rollout_pct must be an integer between 0 and 100." };
  }
  const nextDescription =
    patch.description !== undefined ? patch.description.trim().slice(0, 200) : (existing?.description ?? "");

  if (existing) {
    await env.DB.prepare(
      "UPDATE feature_flags SET enabled = ?, min_role = ?, rollout_pct = ?, description = ?, updated_at = ? WHERE key = ?",
    )
      .bind(nextEnabled, nextRole, nextRollout, nextDescription, nowSecs, cleanKey)
      .run();
  } else {
    await env.DB.prepare(
      "INSERT INTO feature_flags (key, enabled, min_role, rollout_pct, description, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
      .bind(cleanKey, nextEnabled, nextRole, nextRollout, nextDescription, nowSecs)
      .run();
  }

  await recordAudit(env, actor.userId, "flag.update", "feature_flag", cleanKey, "ok", nowSecs);

  return {
    ok: true,
    flag: {
      key: cleanKey,
      enabled: nextEnabled,
      min_role: nextRole,
      rollout_pct: nextRollout,
      description: nextDescription,
      updated_at: nowSecs,
    },
  };
}
