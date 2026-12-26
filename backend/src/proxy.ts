import { isFlagEnabledForPrincipal } from "./flags.ts";
import { requirePermission } from "./rbac.ts";
import { errorResponse, isNonEmptySecret, logInfo, securityHeaders } from "./security.ts";
import type { AuthPrincipal, Permission, WorkerDeps, WorkerEnv } from "./types.ts";

const MAX_AUDIO_BYTES = 25 * 1024 * 1024; // 25 MiB cap
const MAX_CHAT_BYTES = 128 * 1024; // 128 KiB cap

function normalizeUpstreamBase(raw: string | undefined): string | null {
  const trimmed = (raw ?? "https://api.groq.com/openai/v1").trim().replace(/\/+$/, "");
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "https:") return null;
    if (parsed.username || parsed.password) return null;
    return trimmed;
  } catch {
    return null;
  }
}

/**
 * Streams an authenticated STT or LLM cleanup request to the upstream provider
 * using the backend-only `env.GROQ_API_KEY`.
 *
 * Security & privacy invariants:
 * - Upstream API key NEVER leaves the Worker.
 * - Request & response bodies are streamed directly (zero buffering, zero logging).
 */
export async function proxyUpstreamRequest(
  request: Request,
  env: WorkerEnv,
  deps: WorkerDeps,
  principal: AuthPrincipal | null,
  endpointPath: "/audio/transcriptions" | "/chat/completions",
  permission: Permission,
): Promise<Response> {
  const authz = requirePermission(principal, permission);
  if (!authz.ok) {
    return errorResponse(request, env, authz.status, authz.code, authz.message);
  }

  const proxyAllowed = await isFlagEnabledForPrincipal(env, "cloud_proxy", authz.principal);
  if (!proxyAllowed) {
    return errorResponse(request, env, 503, "feature_disabled", "Cloud proxy is currently disabled.");
  }

  if (!isNonEmptySecret(env.GROQ_API_KEY)) {
    return errorResponse(request, env, 503, "upstream_not_configured", "Upstream API key is not configured.");
  }

  const upstreamBase = normalizeUpstreamBase(env.GROQ_UPSTREAM_BASE_URL);
  if (!upstreamBase) {
    return errorResponse(request, env, 503, "invalid_upstream_config", "Upstream base URL must use HTTPS.");
  }

  const maxBytes = endpointPath === "/audio/transcriptions" ? MAX_AUDIO_BYTES : MAX_CHAT_BYTES;
  const contentLenRaw = request.headers.get("Content-Length");
  if (contentLenRaw) {
    const contentLen = Number.parseInt(contentLenRaw, 10);
    if (Number.isFinite(contentLen) && contentLen > maxBytes) {
      return errorResponse(request, env, 413, "payload_too_large", "Request body exceeds allowed size.");
    }
  }

  const upstreamHeaders = new Headers();
  upstreamHeaders.set("Authorization", `Bearer ${env.GROQ_API_KEY}`);
  const contentType = request.headers.get("Content-Type");
  if (contentType) {
    upstreamHeaders.set("Content-Type", contentType);
  }

  const fetchFn = deps.fetchImpl ?? fetch;
  const upstreamResp = await fetchFn(`${upstreamBase}${endpointPath}`, {
    method: "POST",
    headers: upstreamHeaders,
    body: request.body,
  });

  // Allowlist-only structured log: never logs audio, transcripts, prompts, or keys.
  logInfo("proxy_request", {
    endpoint: endpointPath,
    role: authz.principal.role,
    status: upstreamResp.status,
  });

  const respHeaders = new Headers(securityHeaders(request, env));
  const upstreamType = upstreamResp.headers.get("Content-Type");
  if (upstreamType) {
    respHeaders.set("Content-Type", upstreamType);
  }
  const retryAfter = upstreamResp.headers.get("Retry-After");
  if (retryAfter) {
    respHeaders.set("Retry-After", retryAfter);
  }

  return new Response(upstreamResp.body, {
    status: upstreamResp.status,
    headers: respHeaders,
  });
}
