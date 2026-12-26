import {
  authenticateApiKey,
  createUserApiKey,
  listUserApiKeys,
  revokeUserApiKey,
} from "./auth/apiKeys.ts";
import { handleGoogleCallback, startGoogleAuth } from "./auth/google.ts";
import { authenticateSessionCookie, clearSessionCookie } from "./auth/session.ts";
import { evaluateFlags, updateFeatureFlag, type FeatureFlagPatch } from "./flags.ts";
import { handleLiveness, handleReadiness } from "./health.ts";
import { proxyUpstreamRequest } from "./proxy.ts";
import { isValidRole, requirePermission } from "./rbac.ts";
import {
  errorResponse,
  jsonResponse,
  logError,
  recordAudit,
  securityHeaders,
} from "./security.ts";
import type {
  AuthPrincipal,
  ExecutionContextLike,
  UserRecord,
  WorkerDeps,
  WorkerEnv,
} from "./types.ts";

async function resolvePrincipal(
  request: Request,
  env: WorkerEnv,
  nowSecs: number,
): Promise<AuthPrincipal | null> {
  // Check Bearer per-user API key first (CLI / desktop proxy clients), then HttpOnly session cookie.
  const fromApiKey = await authenticateApiKey(request, env, nowSecs);
  if (fromApiKey) return fromApiKey;
  return authenticateSessionCookie(request, env, nowSecs);
}

async function readBoundedJson<T>(request: Request, maxBytes = 16_384): Promise<T | null> {
  const lenHeader = request.headers.get("Content-Length");
  if (lenHeader) {
    const len = Number.parseInt(lenHeader, 10);
    if (Number.isFinite(len) && len > maxBytes) return null;
  }
  try {
    const raw = await request.text();
    if (raw.length > maxBytes) return null;
    if (!raw.trim()) return {} as T;
    return JSON.parse(raw) as T;
  } catch {
    return null;
  }
}

export function createAppFetch(deps: WorkerDeps = {}) {
  return async function handleRequest(
    request: Request,
    env: WorkerEnv,
    _ctx?: ExecutionContextLike,
  ): Promise<Response> {
    const nowSecs = (deps.nowSecs ?? (() => Math.floor(Date.now() / 1000)))();
    const url = new URL(request.url);
    const { pathname } = url;
    const method = request.method.toUpperCase();

    if (method === "OPTIONS") {
      return new Response(null, { status: 204, headers: securityHeaders(request, env) });
    }

    try {
      // 1. Public health probes (zero secrets/PII).
      if (method === "GET" && (pathname === "/health" || pathname === "/healthz")) {
        return handleLiveness(request, env, nowSecs);
      }
      if (method === "GET" && pathname === "/ready") {
        return handleReadiness(request, env, nowSecs);
      }

      // 2. Google OAuth2 (PKCE S256 + RS256 JWKS verification).
      if (method === "GET" && pathname === "/auth/google/start") {
        return startGoogleAuth(request, env, nowSecs);
      }
      if (method === "GET" && pathname === "/auth/google/callback") {
        return handleGoogleCallback(request, env, deps, nowSecs);
      }
      if (method === "POST" && pathname === "/auth/logout") {
        return jsonResponse(
          request,
          env,
          { ok: true },
          200,
          { "Set-Cookie": clearSessionCookie(request) },
        );
      }

      const principal = await resolvePrincipal(request, env, nowSecs);

      // 3. Authenticated profile & GDPR account erasure.
      if (method === "GET" && pathname === "/auth/me") {
        const authz = requirePermission(principal, "profile:read");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        return jsonResponse(request, env, {
          user: {
            id: authz.principal.userId,
            email: authz.principal.email,
            display_name: authz.principal.displayName,
            role: authz.principal.role,
            auth_method: authz.principal.authMethod,
          },
        });
      }
      if (method === "DELETE" && pathname === "/auth/me") {
        const authz = requirePermission(principal, "profile:delete_own");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        await env.DB.prepare("DELETE FROM api_keys WHERE user_id = ?").bind(authz.principal.userId).run();
        await env.DB.prepare("DELETE FROM users WHERE id = ?").bind(authz.principal.userId).run();
        await recordAudit(env, null, "account.delete", "user", authz.principal.userId, "ok", nowSecs);
        return jsonResponse(
          request,
          env,
          { deleted: true },
          200,
          { "Set-Cookie": clearSessionCookie(request) },
        );
      }

      // 4. Per-user API key management (everyone generates their own key; plaintext shown once).
      if (method === "GET" && pathname === "/v1/keys") {
        const authz = requirePermission(principal, "keys:manage_own");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        const keys = await listUserApiKeys(env, authz.principal);
        return jsonResponse(request, env, { keys });
      }
      if (method === "POST" && pathname === "/v1/keys") {
        const authz = requirePermission(principal, "keys:manage_own");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        const body = await readBoundedJson<{ label?: string; expires_in_days?: number | null }>(request);
        if (!body) {
          return errorResponse(request, env, 400, "invalid_json", "Invalid JSON body.");
        }
        const created = await createUserApiKey(
          env,
          authz.principal,
          typeof body.label === "string" ? body.label : "Default Key",
          typeof body.expires_in_days === "number" ? body.expires_in_days : null,
          nowSecs,
        );
        return jsonResponse(request, env, created, 201);
      }
      const keyDeleteMatch = /^\/v1\/keys\/([A-Za-z0-9-]+)$/.exec(pathname);
      if (method === "DELETE" && keyDeleteMatch) {
        const authz = requirePermission(principal, "keys:manage_own");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        const revoked = await revokeUserApiKey(env, authz.principal, keyDeleteMatch[1], nowSecs);
        if (!revoked) {
          return errorResponse(request, env, 404, "key_not_found", "API key not found.");
        }
        return jsonResponse(request, env, { revoked: true });
      }

      // 5. Feature flags (public safe read or authenticated role/rollout evaluation).
      if (method === "GET" && pathname === "/v1/flags") {
        const flags = await evaluateFlags(env, principal);
        return jsonResponse(request, env, { flags, role: principal?.role ?? "viewer" });
      }

      // 6. Admin-only endpoints (strict RBAC).
      const flagPutMatch = /^\/v1\/admin\/flags\/([a-z0-9_]+)$/.exec(pathname);
      if (method === "PUT" && flagPutMatch) {
        const authz = requirePermission(principal, "flags:write");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        const patch = await readBoundedJson<FeatureFlagPatch>(request);
        if (!patch) {
          return errorResponse(request, env, 400, "invalid_json", "Invalid JSON body.");
        }
        const updated = await updateFeatureFlag(env, authz.principal, flagPutMatch[1], patch, nowSecs);
        if (!updated.ok) {
          return errorResponse(request, env, updated.status, "invalid_flag", updated.message);
        }
        return jsonResponse(request, env, { flag: updated.flag });
      }

      if (method === "GET" && pathname === "/v1/admin/users") {
        const authz = requirePermission(principal, "users:list");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        const users = await env.DB.prepare(
          "SELECT id, email, display_name, role, disabled, created_at, last_login_at FROM users ORDER BY created_at DESC LIMIT 200",
        ).all<Omit<UserRecord, "google_sub">>();
        return jsonResponse(request, env, { users: users.results });
      }

      const rolePatchMatch = /^\/v1\/admin\/users\/([A-Za-z0-9-]+)\/role$/.exec(pathname);
      if (method === "PATCH" && rolePatchMatch) {
        const authz = requirePermission(principal, "users:set_role");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        const targetId = rolePatchMatch[1];
        const body = await readBoundedJson<{ role?: string }>(request);
        if (!body || !isValidRole(body.role)) {
          return errorResponse(request, env, 400, "invalid_role", "Role must be viewer, member, pro, or admin.");
        }
        const target = await env.DB.prepare(
          "SELECT id, role FROM users WHERE id = ?",
        )
          .bind(targetId)
          .first<{ id: string; role: string }>();
        if (!target) {
          return errorResponse(request, env, 404, "user_not_found", "User not found.");
        }
        if (target.role === "admin" && body.role !== "admin") {
          const adminCount = await env.DB.prepare(
            "SELECT COUNT(*) AS count FROM users WHERE role = 'admin' AND disabled = 0",
          ).first<{ count: number }>();
          if ((adminCount?.count ?? 0) <= 1) {
            return errorResponse(request, env, 409, "last_admin", "Cannot demote the last active admin.");
          }
        }
        await env.DB.prepare("UPDATE users SET role = ? WHERE id = ?")
          .bind(body.role, targetId)
          .run();
        await recordAudit(env, authz.principal.userId, "user.set_role", "user", targetId, "ok", nowSecs);
        return jsonResponse(request, env, { id: targetId, role: body.role });
      }

      if (method === "GET" && pathname === "/v1/admin/audit") {
        const authz = requirePermission(principal, "audit:read");
        if (!authz.ok) {
          return errorResponse(request, env, authz.status, authz.code, authz.message);
        }
        const logs = await env.DB.prepare(
          "SELECT id, actor_user_id, action, target_type, target_id, status, created_at FROM audit_logs ORDER BY created_at DESC LIMIT 200",
        ).all();
        return jsonResponse(request, env, { logs: logs.results });
      }

      // 7. Authenticated STT & LLM cleanup proxy (backend keeps GROQ_API_KEY private).
      if (method === "POST" && pathname === "/v1/audio/transcriptions") {
        if (principal?.authMethod !== "api_key") {
          return errorResponse(request, env, 401, "api_key_required", "Provide your personal Yap API key via Authorization: Bearer yap_live_...");
        }
        return proxyUpstreamRequest(request, env, deps, principal, "/audio/transcriptions", "dictate:stt");
      }
      if (method === "POST" && pathname === "/v1/chat/completions") {
        if (principal?.authMethod !== "api_key") {
          return errorResponse(request, env, 401, "api_key_required", "Provide your personal Yap API key via Authorization: Bearer yap_live_...");
        }
        return proxyUpstreamRequest(request, env, deps, principal, "/chat/completions", "dictate:cleanup");
      }

      return errorResponse(request, env, 404, "not_found", "Endpoint not found.");
    } catch (err) {
      logError("unhandled_worker_error", {
        path: pathname,
        method,
        error: err instanceof Error ? err.message : "unknown",
      });
      return errorResponse(request, env, 500, "internal_error", "Internal server error.");
    }
  };
}

export default {
  fetch: createAppFetch(),
};
