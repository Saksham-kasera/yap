import { isNonEmptySecret, jsonResponse } from "./security.ts";
import type { WorkerEnv } from "./types.ts";

/** Liveness probe (`GET /health` & `GET /healthz`). Zero secrets or PII exposed. */
export function handleLiveness(request: Request, env: WorkerEnv, nowSecs: number): Response {
  return jsonResponse(request, env, {
    status: "ok",
    app: env.APP_NAME || "Yap",
    version: env.APP_VERSION || "0.1.0",
    timestamp: nowSecs,
  });
}

/**
 * Readiness probe (`GET /ready`).
 * Verifies D1 connectivity (`SELECT 1`) and boolean presence of required server-side secrets
 * without ever revealing secret values.
 */
export async function handleReadiness(request: Request, env: WorkerEnv, nowSecs: number): Promise<Response> {
  let dbOk = false;
  try {
    const row = await env.DB.prepare("SELECT 1 AS ok").first<{ ok: number }>();
    dbOk = row?.ok === 1;
  } catch {
    dbOk = false;
  }

  const secretsConfigured = {
    groq_api_key: isNonEmptySecret(env.GROQ_API_KEY),
    google_client_id: isNonEmptySecret(env.GOOGLE_CLIENT_ID),
    google_client_secret: isNonEmptySecret(env.GOOGLE_CLIENT_SECRET),
    session_signing_secret: isNonEmptySecret(env.SESSION_SIGNING_SECRET),
    api_key_pepper: isNonEmptySecret(env.API_KEY_PEPPER),
  };

  const allSecretsOk = Object.values(secretsConfigured).every(Boolean);
  const ready = dbOk && allSecretsOk;

  return jsonResponse(
    request,
    env,
    {
      status: ready ? "ready" : "not_ready",
      checks: {
        database: dbOk ? "ok" : "unavailable",
        secrets: secretsConfigured,
      },
      timestamp: nowSecs,
    },
    ready ? 200 : 503,
  );
}
