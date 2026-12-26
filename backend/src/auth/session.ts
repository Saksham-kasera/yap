import {
  base64UrlDecode,
  base64UrlEncode,
  constantTimeEqual,
  hmacSha256Bytes,
  isHttpsRequest,
  parseCookies,
} from "../security.ts";
import type { AuthPrincipal, UserRecord, WorkerEnv } from "../types.ts";

export const SESSION_COOKIE_NAME = "yap_session";
export const SESSION_TTL_SECS = 60 * 60 * 24; // 24 hours

interface SessionPayload {
  sub: string;
  iat: number;
  exp: number;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export async function signToken(
  payload: Record<string, unknown>,
  secret: string,
): Promise<string> {
  const headerB64 = base64UrlEncode(encoder.encode(JSON.stringify({ alg: "HS256", typ: "JWT" })));
  const payloadB64 = base64UrlEncode(encoder.encode(JSON.stringify(payload)));
  const signingInput = `${headerB64}.${payloadB64}`;
  const sigBytes = await hmacSha256Bytes(secret, signingInput);
  return `${signingInput}.${base64UrlEncode(sigBytes)}`;
}

export async function verifySignedToken<T extends Record<string, unknown>>(
  token: string,
  secret: string,
  nowSecs: number,
): Promise<T | null> {
  const parts = token.split(".");
  if (parts.length !== 3) return null;
  const [headerB64, payloadB64, sigB64] = parts;
  if (!headerB64 || !payloadB64 || !sigB64) return null;

  let header: { alg?: string };
  try {
    header = JSON.parse(decoder.decode(base64UrlDecode(headerB64)));
  } catch {
    return null;
  }
  if (header.alg !== "HS256") return null;

  const expectedSig = base64UrlEncode(await hmacSha256Bytes(secret, `${headerB64}.${payloadB64}`));
  const valid = await constantTimeEqual(sigB64, expectedSig);
  if (!valid) return null;

  let payload: T;
  try {
    payload = JSON.parse(decoder.decode(base64UrlDecode(payloadB64))) as T;
  } catch {
    return null;
  }

  const exp = payload.exp;
  if (typeof exp !== "number" || exp <= nowSecs) return null;
  return payload;
}

export async function createSessionCookie(
  request: Request,
  userId: string,
  secret: string,
  nowSecs: number,
): Promise<string> {
  const payload: SessionPayload = {
    sub: userId,
    iat: nowSecs,
    exp: nowSecs + SESSION_TTL_SECS,
  };
  const jwt = await signToken(payload as unknown as Record<string, unknown>, secret);
  const secureAttr = isHttpsRequest(request) ? "; Secure" : "";
  return `${SESSION_COOKIE_NAME}=${encodeURIComponent(jwt)}; HttpOnly; SameSite=Lax; Path=/; Max-Age=${SESSION_TTL_SECS}${secureAttr}`;
}

export function clearSessionCookie(request: Request): string {
  const secureAttr = isHttpsRequest(request) ? "; Secure" : "";
  return `${SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0${secureAttr}`;
}

export async function authenticateSessionCookie(
  request: Request,
  env: WorkerEnv,
  nowSecs: number,
): Promise<AuthPrincipal | null> {
  if (!env.SESSION_SIGNING_SECRET) return null;
  const cookies = parseCookies(request.headers.get("Cookie"));
  const token = cookies[SESSION_COOKIE_NAME];
  if (!token) return null;

  const payload = await verifySignedToken<Record<string, unknown>>(
    token,
    env.SESSION_SIGNING_SECRET,
    nowSecs,
  );
  if (!payload || typeof payload.sub !== "string" || !payload.sub) return null;

  const user = await env.DB.prepare(
    "SELECT id, google_sub, email, display_name, role, disabled, created_at, last_login_at FROM users WHERE id = ?",
  )
    .bind(payload.sub)
    .first<UserRecord>();
  if (!user || user.disabled !== 0) return null;

  return {
    userId: user.id,
    email: user.email,
    displayName: user.display_name,
    role: user.role,
    authMethod: "session",
  };
}
