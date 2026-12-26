import {
  base64UrlDecode,
  base64UrlEncode,
  constantTimeEqual,
  errorResponse,
  isHttpsRequest,
  isNonEmptySecret,
  jsonResponse,
  parseCookies,
  randomBase64Url,
  recordAudit,
  sha256Bytes,
} from "../security.ts";
import { createSessionCookie, signToken, verifySignedToken } from "./session.ts";
import type { GoogleJwksFetcher, JsonWebKeyWithKid, UserRecord, UserRole, WorkerDeps, WorkerEnv } from "../types.ts";

const OAUTH_STATE_COOKIE = "yap_oauth_state";
const GOOGLE_AUTH_ENDPOINT = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_ENDPOINT = "https://oauth2.googleapis.com/token";
const GOOGLE_JWKS_URL = "https://www.googleapis.com/oauth2/v3/certs";
const OAUTH_STATE_TTL_SECS = 600; // 10 minutes

const decoder = new TextDecoder();

interface OAuthStateCookiePayload {
  state: string;
  nonce: string;
  code_verifier: string;
  exp: number;
}

export interface VerifiedGoogleClaims {
  sub: string;
  email: string;
  name: string;
  email_verified: boolean;
}

function parseBootstrapAdminEmails(raw: string | undefined): Set<string> {
  const out = new Set<string>();
  if (!raw) return out;
  for (const part of raw.split(",")) {
    const email = part.trim().toLowerCase();
    if (email) out.add(email);
  }
  return out;
}

export async function defaultGoogleJwksFetcher(fetchImpl: typeof fetch = fetch): Promise<{ keys: JsonWebKeyWithKid[] }> {
  const resp = await fetchImpl(GOOGLE_JWKS_URL, {
    headers: { Accept: "application/json" },
  });
  if (!resp.ok) {
    throw new Error(`Google JWKS fetch failed (HTTP ${resp.status})`);
  }
  return (await resp.json()) as { keys: JsonWebKeyWithKid[] };
}

/**
 * Verifies a Google OIDC `id_token` (RS256) strictly via Web Crypto against Google's JWKS.
 * Checks algorithm, key ID, RS256 signature, issuer, audience, expiry, nonce, and `email_verified`.
 */
export async function verifyGoogleIdToken(
  idToken: string,
  expectedClientId: string,
  expectedNonce: string,
  nowSecs: number,
  jwksFetcher: GoogleJwksFetcher = () => defaultGoogleJwksFetcher(),
): Promise<VerifiedGoogleClaims | null> {
  const parts = idToken.split(".");
  if (parts.length !== 3) return null;
  const [headerB64, payloadB64, sigB64] = parts;
  if (!headerB64 || !payloadB64 || !sigB64) return null;

  let header: { alg?: string; kid?: string };
  let claims: Record<string, unknown>;
  let sigBytes: Uint8Array;
  try {
    header = JSON.parse(decoder.decode(base64UrlDecode(headerB64)));
    claims = JSON.parse(decoder.decode(base64UrlDecode(payloadB64)));
    sigBytes = base64UrlDecode(sigB64);
  } catch {
    return null;
  }

  if (header.alg !== "RS256" || typeof header.kid !== "string" || !header.kid) {
    return null;
  }

  let jwks: { keys: JsonWebKeyWithKid[] };
  try {
    jwks = await jwksFetcher();
  } catch {
    return null;
  }
  const jwk = jwks.keys.find((k) => k.kid === header.kid && k.kty === "RSA");
  if (!jwk) return null;

  let cryptoKey: CryptoKey;
  try {
    cryptoKey = await crypto.subtle.importKey(
      "jwk",
      jwk,
      { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
      false,
      ["verify"],
    );
  } catch {
    return null;
  }

  const signedBytes = new TextEncoder().encode(`${headerB64}.${payloadB64}`);
  const signatureOk = await crypto.subtle.verify(
    "RSASSA-PKCS1-v1_5",
    cryptoKey,
    sigBytes as BufferSource,
    signedBytes,
  );
  if (!signatureOk) return null;

  const iss = claims.iss;
  if (iss !== "https://accounts.google.com" && iss !== "accounts.google.com") return null;
  if (claims.aud !== expectedClientId) return null;
  if (typeof claims.exp !== "number" || claims.exp <= nowSecs) return null;
  if (typeof claims.nonce !== "string" || !(await constantTimeEqual(claims.nonce, expectedNonce))) {
    return null;
  }
  if (claims.email_verified !== true) return null;
  if (typeof claims.sub !== "string" || !claims.sub) return null;
  if (typeof claims.email !== "string" || !claims.email) return null;

  const email = claims.email.trim().toLowerCase();
  const displayName =
    typeof claims.name === "string" && claims.name.trim().length > 0
      ? claims.name.trim().slice(0, 80)
      : email.split("@")[0];

  return {
    sub: claims.sub,
    email,
    name: displayName,
    email_verified: true,
  };
}

export async function startGoogleAuth(
  request: Request,
  env: WorkerEnv,
  nowSecs: number,
): Promise<Response> {
  if (
    !isNonEmptySecret(env.GOOGLE_CLIENT_ID) ||
    !isNonEmptySecret(env.SESSION_SIGNING_SECRET) ||
    !isNonEmptySecret(env.GOOGLE_REDIRECT_URI)
  ) {
    return errorResponse(request, env, 503, "auth_not_configured", "Google authentication is not configured.");
  }

  const state = randomBase64Url(24);
  const nonce = randomBase64Url(24);
  const codeVerifier = randomBase64Url(32);
  const codeChallenge = base64UrlEncode(await sha256Bytes(codeVerifier));

  const cookiePayload: OAuthStateCookiePayload = {
    state,
    nonce,
    code_verifier: codeVerifier,
    exp: nowSecs + OAUTH_STATE_TTL_SECS,
  };
  const signedState = await signToken(
    cookiePayload as unknown as Record<string, unknown>,
    env.SESSION_SIGNING_SECRET,
  );

  const authUrl = new URL(GOOGLE_AUTH_ENDPOINT);
  authUrl.searchParams.set("client_id", env.GOOGLE_CLIENT_ID);
  authUrl.searchParams.set("redirect_uri", env.GOOGLE_REDIRECT_URI);
  authUrl.searchParams.set("response_type", "code");
  authUrl.searchParams.set("scope", "openid email profile");
  authUrl.searchParams.set("state", state);
  authUrl.searchParams.set("nonce", nonce);
  authUrl.searchParams.set("code_challenge", codeChallenge);
  authUrl.searchParams.set("code_challenge_method", "S256");
  authUrl.searchParams.set("prompt", "select_account");

  const secureAttr = isHttpsRequest(request) ? "; Secure" : "";
  const headers = new Headers({
    Location: authUrl.toString(),
    "Cache-Control": "no-store",
    "Set-Cookie": `${OAUTH_STATE_COOKIE}=${encodeURIComponent(signedState)}; HttpOnly; SameSite=Lax; Path=/auth/google; Max-Age=${OAUTH_STATE_TTL_SECS}${secureAttr}`,
  });

  return new Response(null, { status: 302, headers });
}

export async function handleGoogleCallback(
  request: Request,
  env: WorkerEnv,
  deps: WorkerDeps,
  nowSecs: number,
): Promise<Response> {
  if (
    !isNonEmptySecret(env.GOOGLE_CLIENT_ID) ||
    !isNonEmptySecret(env.GOOGLE_CLIENT_SECRET) ||
    !isNonEmptySecret(env.SESSION_SIGNING_SECRET)
  ) {
    return errorResponse(request, env, 503, "auth_not_configured", "Google authentication is not configured.");
  }

  const url = new URL(request.url);
  const code = url.searchParams.get("code");
  const returnedState = url.searchParams.get("state");
  if (!code || !returnedState) {
    return errorResponse(request, env, 400, "invalid_callback", "Missing OAuth code or state.");
  }

  const cookies = parseCookies(request.headers.get("Cookie"));
  const stateCookie = cookies[OAUTH_STATE_COOKIE];
  if (!stateCookie) {
    return errorResponse(request, env, 400, "missing_oauth_state", "OAuth state cookie missing or expired.");
  }

  const statePayload = await verifySignedToken<Record<string, unknown>>(
    stateCookie,
    env.SESSION_SIGNING_SECRET,
    nowSecs,
  );
  if (
    !statePayload ||
    typeof statePayload.state !== "string" ||
    typeof statePayload.nonce !== "string" ||
    typeof statePayload.code_verifier !== "string"
  ) {
    return errorResponse(request, env, 400, "invalid_oauth_state", "OAuth state verification failed.");
  }

  const stateMatches = await constantTimeEqual(returnedState, statePayload.state);
  if (!stateMatches) {
    return errorResponse(request, env, 400, "state_mismatch", "OAuth state mismatch.");
  }

  const fetchFn = deps.fetchImpl ?? fetch;
  const tokenResp = await fetchFn(GOOGLE_TOKEN_ENDPOINT, {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({
      code,
      client_id: env.GOOGLE_CLIENT_ID,
      client_secret: env.GOOGLE_CLIENT_SECRET,
      redirect_uri: env.GOOGLE_REDIRECT_URI,
      grant_type: "authorization_code",
      code_verifier: statePayload.code_verifier,
    }).toString(),
  });
  if (!tokenResp.ok) {
    return errorResponse(request, env, 401, "oauth_exchange_failed", "Google token exchange failed.");
  }

  const tokenData = (await tokenResp.json()) as { id_token?: string };
  if (!tokenData.id_token) {
    return errorResponse(request, env, 401, "missing_id_token", "Google response lacked an ID token.");
  }

  const claims = await verifyGoogleIdToken(
    tokenData.id_token,
    env.GOOGLE_CLIENT_ID,
    statePayload.nonce,
    nowSecs,
    deps.googleJwksFetcher ?? (() => defaultGoogleJwksFetcher(fetchFn)),
  );
  if (!claims) {
    return errorResponse(request, env, 401, "invalid_id_token", "Google ID token verification failed.");
  }

  const adminEmails = parseBootstrapAdminEmails(env.ADMIN_BOOTSTRAP_EMAILS);
  const existing = await env.DB.prepare(
    "SELECT id, google_sub, email, display_name, role, disabled, created_at, last_login_at FROM users WHERE google_sub = ? OR email = ?",
  )
    .bind(claims.sub, claims.email)
    .first<UserRecord>();

  let userId: string;
  let role: UserRole;

  if (existing) {
    if (existing.disabled !== 0) {
      await recordAudit(env, existing.id, "auth.google_login", "user", existing.id, "denied", nowSecs);
      return errorResponse(request, env, 403, "account_disabled", "This account is disabled.");
    }
    userId = existing.id;
    role = adminEmails.has(claims.email) ? "admin" : existing.role;
    await env.DB.prepare(
      "UPDATE users SET google_sub = ?, display_name = ?, role = ?, last_login_at = ? WHERE id = ?",
    )
      .bind(claims.sub, claims.name, role, nowSecs, userId)
      .run();
  } else {
    userId = crypto.randomUUID();
    role = adminEmails.has(claims.email) ? "admin" : "member";
    await env.DB.prepare(
      "INSERT INTO users (id, google_sub, email, display_name, role, disabled, created_at, last_login_at) VALUES (?, ?, ?, ?, ?, 0, ?, ?)",
    )
      .bind(userId, claims.sub, claims.email, claims.name, role, nowSecs, nowSecs)
      .run();
  }

  await recordAudit(env, userId, "auth.google_login", "user", userId, "ok", nowSecs);

  const sessionCookie = await createSessionCookie(request, userId, env.SESSION_SIGNING_SECRET, nowSecs);
  const secureAttr = isHttpsRequest(request) ? "; Secure" : "";
  const clearStateCookie = `${OAUTH_STATE_COOKIE}=; HttpOnly; SameSite=Lax; Path=/auth/google; Max-Age=0${secureAttr}`;

  const resp = jsonResponse(
    request,
    env,
    {
      user: {
        id: userId,
        email: claims.email,
        display_name: claims.name,
        role,
      },
    },
    200,
    { "Set-Cookie": sessionCookie },
  );
  resp.headers.append("Set-Cookie", clearStateCookie);
  return resp;
}
