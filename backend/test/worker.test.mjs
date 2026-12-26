import assert from "node:assert/strict";
import test from "node:test";

import { createAppFetch } from "../src/index.ts";
import { verifyGoogleIdToken } from "../src/auth/google.ts";
import { base64UrlEncode } from "../src/security.ts";

/** Minimal in-memory D1 mock supporting every prepared query used by the Worker. */
function createMockDb() {
  const users = new Map();
  const apiKeys = new Map();
  const flags = new Map([
    ["cloud_proxy", { key: "cloud_proxy", enabled: 1, min_role: "member", rollout_pct: 100, description: "Proxy", updated_at: 1 }],
    ["edit_mode", { key: "edit_mode", enabled: 1, min_role: "pro", rollout_pct: 100, description: "Edit", updated_at: 1 }],
    ["uia_context_opt_in", { key: "uia_context_opt_in", enabled: 0, min_role: "pro", rollout_pct: 100, description: "UIA", updated_at: 1 }],
  ]);
  const auditLogs = [];

  return {
    users,
    apiKeys,
    flags,
    auditLogs,
    prepare(query) {
      let args = [];
      const stmt = {
        bind(...values) {
          args = values;
          return stmt;
        },
        async first() {
          if (query.startsWith("SELECT 1 AS ok")) return { ok: 1 };
          if (query.includes("FROM users WHERE id = ?")) {
            const u = users.get(args[0]);
            return u ? { ...u } : null;
          }
          if (query.includes("FROM users WHERE google_sub = ? OR email = ?")) {
            for (const u of users.values()) {
              if (u.google_sub === args[0] || u.email === args[1]) return { ...u };
            }
            return null;
          }
          if (query.includes("SELECT COUNT(*) AS count FROM users WHERE role = 'admin'")) {
            let count = 0;
            for (const u of users.values()) {
              if (u.role === "admin" && u.disabled === 0) count += 1;
            }
            return { count };
          }
          if (query.includes("FROM api_keys WHERE key_hash = ?")) {
            for (const k of apiKeys.values()) {
              if (k.key_hash === args[0]) return { ...k };
            }
            return null;
          }
          if (query.includes("FROM feature_flags WHERE key = ?")) {
            const f = flags.get(args[0]);
            return f ? { ...f } : null;
          }
          return null;
        },
        async all() {
          if (query.includes("FROM api_keys WHERE user_id = ?")) {
            const results = [...apiKeys.values()]
              .filter((k) => k.user_id === args[0])
              .map(({ key_hash, ...pub }) => ({ ...pub }));
            return { results };
          }
          if (query.includes("FROM feature_flags ORDER BY")) {
            return { results: [...flags.values()].map((f) => ({ ...f })) };
          }
          if (query.includes("FROM users ORDER BY")) {
            return { results: [...users.values()].map(({ google_sub, ...pub }) => ({ ...pub })) };
          }
          if (query.includes("FROM audit_logs ORDER BY")) {
            return { results: [...auditLogs].reverse() };
          }
          return { results: [] };
        },
        async run() {
          if (query.startsWith("INSERT INTO users")) {
            const [id, google_sub, email, display_name, role, created_at, last_login_at] = args;
            users.set(id, { id, google_sub, email, display_name, role, disabled: 0, created_at, last_login_at });
            return { success: true, meta: { changes: 1 } };
          }
          if (query.startsWith("UPDATE users SET google_sub = ?")) {
            const [google_sub, display_name, role, last_login_at, id] = args;
            const u = users.get(id);
            if (!u) return { success: true, meta: { changes: 0 } };
            Object.assign(u, { google_sub, display_name, role, last_login_at });
            return { success: true, meta: { changes: 1 } };
          }
          if (query.startsWith("UPDATE users SET role = ?")) {
            const [role, id] = args;
            const u = users.get(id);
            if (!u) return { success: true, meta: { changes: 0 } };
            u.role = role;
            return { success: true, meta: { changes: 1 } };
          }
          if (query.startsWith("DELETE FROM users WHERE id = ?")) {
            const deleted = users.delete(args[0]) ? 1 : 0;
            return { success: true, meta: { changes: deleted } };
          }
          if (query.startsWith("INSERT INTO api_keys")) {
            const [id, user_id, label, key_prefix, key_hash, created_at, expires_at] = args;
            apiKeys.set(id, { id, user_id, label, key_prefix, key_hash, created_at, last_used_at: null, expires_at, revoked_at: null });
            return { success: true, meta: { changes: 1 } };
          }
          if (query.startsWith("UPDATE api_keys SET revoked_at = ?")) {
            const [revoked_at, id, user_id] = args;
            const k = apiKeys.get(id);
            if (!k || k.user_id !== user_id || k.revoked_at !== null) {
              return { success: true, meta: { changes: 0 } };
            }
            k.revoked_at = revoked_at;
            return { success: true, meta: { changes: 1 } };
          }
          if (query.startsWith("DELETE FROM api_keys WHERE user_id = ?")) {
            let changes = 0;
            for (const [id, k] of apiKeys.entries()) {
              if (k.user_id === args[0]) {
                apiKeys.delete(id);
                changes += 1;
              }
            }
            return { success: true, meta: { changes } };
          }
          if (query.startsWith("UPDATE feature_flags SET")) {
            const [enabled, min_role, rollout_pct, description, updated_at, key] = args;
            flags.set(key, { key, enabled, min_role, rollout_pct, description, updated_at });
            return { success: true, meta: { changes: 1 } };
          }
          if (query.startsWith("INSERT INTO feature_flags")) {
            const [key, enabled, min_role, rollout_pct, description, updated_at] = args;
            flags.set(key, { key, enabled, min_role, rollout_pct, description, updated_at });
            return { success: true, meta: { changes: 1 } };
          }
          if (query.startsWith("INSERT INTO audit_logs")) {
            const [id, actor_user_id, action, target_type, target_id, status, created_at] = args;
            auditLogs.push({ id, actor_user_id, action, target_type, target_id, status, created_at });
            return { success: true, meta: { changes: 1 } };
          }
          return { success: true, meta: { changes: 0 } };
        },
      };
      return stmt;
    },
  };
}

function makeEnv(db, overrides = {}) {
  return {
    DB: db,
    APP_NAME: "Yap",
    APP_VERSION: "0.1.0",
    GROQ_UPSTREAM_BASE_URL: "https://api.groq.com/openai/v1",
    GOOGLE_REDIRECT_URI: "https://yap.example.com/auth/google/callback",
    CORS_ALLOWED_ORIGINS: "http://localhost:5173",
    ADMIN_BOOTSTRAP_EMAILS: "admin@example.com",
    GROQ_API_KEY: "gsk_server_only_secret_test_key",
    GOOGLE_CLIENT_ID: "google-client-id.apps.googleusercontent.com",
    GOOGLE_CLIENT_SECRET: "google-client-secret",
    SESSION_SIGNING_SECRET: "session-secret-0123456789abcdef0123456789",
    API_KEY_PEPPER: "pepper-secret-0123456789abcdef0123456789",
    ...overrides,
  };
}

async function seedSessionCookie(handler, env, userId, email, role) {
  env.DB.users.set(userId, {
    id: userId,
    google_sub: `sub-${userId}`,
    email,
    display_name: email.split("@")[0],
    role,
    disabled: 0,
    created_at: 1000,
    last_login_at: 1000,
  });
  // Sign session directly via the module so cookies match production verification 1:1.
  const { createSessionCookie } = await import("../src/auth/session.ts");
  const cookieHeader = await createSessionCookie(
    new Request("https://yap.example.com/"),
    userId,
    env.SESSION_SIGNING_SECRET,
    1735200000,
  );
  return cookieHeader.split(";")[0];
}

test("health and readiness probes enforce security headers and hide secret values", async () => {
  const db = createMockDb();
  const env = makeEnv(db);
  const handler = createAppFetch({ nowSecs: () => 1735200000 });

  const live = await handler(new Request("https://yap.example.com/health"), env);
  assert.equal(live.status, 200);
  assert.equal(live.headers.get("X-Content-Type-Options"), "nosniff");
  assert.equal(live.headers.get("X-Frame-Options"), "DENY");
  assert.equal(live.headers.get("Referrer-Policy"), "no-referrer");
  const liveBody = await live.json();
  assert.equal(liveBody.status, "ok");

  const ready = await handler(new Request("https://yap.example.com/ready"), env);
  assert.equal(ready.status, 200);
  const readyText = await ready.text();
  assert.ok(!readyText.includes("gsk_server_only_secret_test_key"));
  assert.equal(JSON.parse(readyText).status, "ready");

  const broken = await handler(
    new Request("https://yap.example.com/ready"),
    makeEnv(db, { GROQ_API_KEY: "" }),
  );
  assert.equal(broken.status, 503);
  assert.equal((await broken.json()).status, "not_ready");
});

test("RBAC enforces viewer, member, pro, and admin permissions plus last-admin guard", async () => {
  const db = createMockDb();
  const env = makeEnv(db);
  const handler = createAppFetch({ nowSecs: () => 1735200000 });

  const viewerCookie = await seedSessionCookie(handler, env, "u-viewer", "v@example.com", "viewer");
  const memberCookie = await seedSessionCookie(handler, env, "u-member", "m@example.com", "member");
  const adminCookie = await seedSessionCookie(handler, env, "u-admin", "admin@example.com", "admin");

  // Viewer cannot create API keys or view admin users
  const viewerKeyCreate = await handler(
    new Request("https://yap.example.com/v1/keys", {
      method: "POST",
      headers: { Cookie: viewerCookie, "Content-Type": "application/json" },
      body: JSON.stringify({ label: "nope" }),
    }),
    env,
  );
  assert.equal(viewerKeyCreate.status, 403);

  // Member cannot write feature flags or list users
  const memberFlagPut = await handler(
    new Request("https://yap.example.com/v1/admin/flags/cloud_proxy", {
      method: "PUT",
      headers: { Cookie: memberCookie, "Content-Type": "application/json" },
      body: JSON.stringify({ enabled: false }),
    }),
    env,
  );
  assert.equal(memberFlagPut.status, 403);

  // Admin can list users and promote member -> pro
  const adminUsers = await handler(
    new Request("https://yap.example.com/v1/admin/users", { headers: { Cookie: adminCookie } }),
    env,
  );
  assert.equal(adminUsers.status, 200);

  const promote = await handler(
    new Request("https://yap.example.com/v1/admin/users/u-member/role", {
      method: "PATCH",
      headers: { Cookie: adminCookie, "Content-Type": "application/json" },
      body: JSON.stringify({ role: "pro" }),
    }),
    env,
  );
  assert.equal(promote.status, 200);
  assert.equal((await promote.json()).role, "pro");

  // Last admin cannot be demoted
  const demoteSelf = await handler(
    new Request("https://yap.example.com/v1/admin/users/u-admin/role", {
      method: "PATCH",
      headers: { Cookie: adminCookie, "Content-Type": "application/json" },
      body: JSON.stringify({ role: "member" }),
    }),
    env,
  );
  assert.equal(demoteSelf.status, 409);
});

test("per-user API keys prevent IDOR, hide plaintext after creation, and proxy injects backend key", async () => {
  const db = createMockDb();
  const env = makeEnv(db);
  let capturedUpstreamAuth = null;

  const handler = createAppFetch({
    nowSecs: () => 1735200000,
    fetchImpl: async (_url, init) => {
      capturedUpstreamAuth = new Headers(init?.headers).get("Authorization");
      return new Response(JSON.stringify({ text: "hello" }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    },
  });

  const aliceCookie = await seedSessionCookie(handler, env, "u-alice", "alice@example.com", "member");
  const bobCookie = await seedSessionCookie(handler, env, "u-bob", "bob@example.com", "member");

  const createRes = await handler(
    new Request("https://yap.example.com/v1/keys", {
      method: "POST",
      headers: { Cookie: aliceCookie, "Content-Type": "application/json" },
      body: JSON.stringify({ label: "Laptop" }),
    }),
    env,
  );
  assert.equal(createRes.status, 201);
  const created = await createRes.json();
  assert.ok(created.key.startsWith("yap_live_"));

  // List omits hash and plaintext
  const listRes = await handler(
    new Request("https://yap.example.com/v1/keys", { headers: { Cookie: aliceCookie } }),
    env,
  );
  const listText = await listRes.text();
  assert.ok(!listText.includes(created.key));
  assert.ok(!listText.includes("key_hash"));

  // IDOR block: Bob cannot revoke Alice's key
  const bobRevoke = await handler(
    new Request(`https://yap.example.com/v1/keys/${created.record.id}`, {
      method: "DELETE",
      headers: { Cookie: bobCookie },
    }),
    env,
  );
  assert.equal(bobRevoke.status, 404);

  // Proxy injects server-side GROQ_API_KEY and NEVER sends Alice's key upstream
  const proxyRes = await handler(
    new Request("https://yap.example.com/v1/chat/completions", {
      method: "POST",
      headers: {
        Authorization: `Bearer ${created.key}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ model: "openai/gpt-oss-20b", messages: [] }),
    }),
    env,
  );
  assert.equal(proxyRes.status, 200);
  assert.equal(capturedUpstreamAuth, "Bearer gsk_server_only_secret_test_key");

  // Revoke Alice's key -> proxy immediately rejects with 401
  const aliceRevoke = await handler(
    new Request(`https://yap.example.com/v1/keys/${created.record.id}`, {
      method: "DELETE",
      headers: { Cookie: aliceCookie },
    }),
    env,
  );
  assert.equal(aliceRevoke.status, 200);

  const deniedProxy = await handler(
    new Request("https://yap.example.com/v1/chat/completions", {
      method: "POST",
      headers: {
        Authorization: `Bearer ${created.key}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({}),
    }),
    env,
  );
  assert.equal(deniedProxy.status, 401);
});

test("feature flags respect min_role, kill-switch, and GDPR account deletion", async () => {
  const db = createMockDb();
  const env = makeEnv(db);
  const handler = createAppFetch({ nowSecs: () => 1735200000 });

  const memberCookie = await seedSessionCookie(handler, env, "u-m", "m@example.com", "member");
  const adminCookie = await seedSessionCookie(handler, env, "u-a", "admin@example.com", "admin");

  const memberFlags = await (
    await handler(new Request("https://yap.example.com/v1/flags", { headers: { Cookie: memberCookie } }), env)
  ).json();
  assert.equal(memberFlags.flags.cloud_proxy, true);
  assert.equal(memberFlags.flags.edit_mode, false); // requires pro
  assert.equal(memberFlags.flags.uia_context_opt_in, false); // strictly off by default

  // Admin disables cloud_proxy kill-switch
  await handler(
    new Request("https://yap.example.com/v1/admin/flags/cloud_proxy", {
      method: "PUT",
      headers: { Cookie: adminCookie, "Content-Type": "application/json" },
      body: JSON.stringify({ enabled: false }),
    }),
    env,
  );
  const created = await (
    await handler(
      new Request("https://yap.example.com/v1/keys", {
        method: "POST",
        headers: { Cookie: memberCookie, "Content-Type": "application/json" },
        body: JSON.stringify({ label: "PC" }),
      }),
      env,
    )
  ).json();
  const blocked = await handler(
    new Request("https://yap.example.com/v1/audio/transcriptions", {
      method: "POST",
      headers: { Authorization: `Bearer ${created.key}` },
    }),
    env,
  );
  assert.equal(blocked.status, 503);

  // GDPR self-erasure removes user and keys
  const del = await handler(
    new Request("https://yap.example.com/auth/me", { method: "DELETE", headers: { Cookie: memberCookie } }),
    env,
  );
  assert.equal(del.status, 200);
  assert.equal(db.users.has("u-m"), false);
  assert.equal(db.apiKeys.size, 0);
});

test("Google OAuth start sets PKCE + state cookie and verifyGoogleIdToken validates RS256 JWKS strictly", async () => {
  const db = createMockDb();
  const env = makeEnv(db);
  const handler = createAppFetch({ nowSecs: () => 1735200000 });

  const startRes = await handler(new Request("https://yap.example.com/auth/google/start"), env);
  assert.equal(startRes.status, 302);
  const location = new URL(startRes.headers.get("Location"));
  assert.equal(location.searchParams.get("code_challenge_method"), "S256");
  assert.ok(location.searchParams.get("state"));
  assert.ok(location.searchParams.get("nonce"));
  assert.ok(startRes.headers.get("Set-Cookie")?.includes("HttpOnly"));

  // Generate an ephemeral RS256 keypair to test real Web Crypto ID-token verification.
  const pair = await crypto.subtle.generateKey(
    { name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" },
    true,
    ["sign", "verify"],
  );
  const pubJwk = { ...(await crypto.subtle.exportKey("jwk", pair.publicKey)), kid: "k1", alg: "RS256", use: "sig" };
  const jwksFetcher = async () => ({ keys: [pubJwk] });

  async function mint(claims) {
    const enc = new TextEncoder();
    const h = base64UrlEncode(enc.encode(JSON.stringify({ alg: "RS256", kid: "k1", typ: "JWT" })));
    const p = base64UrlEncode(enc.encode(JSON.stringify(claims)));
    const sig = new Uint8Array(await crypto.subtle.sign("RSASSA-PKCS1-v1_5", pair.privateKey, enc.encode(`${h}.${p}`)));
    return `${h}.${p}.${base64UrlEncode(sig)}`;
  }

  const validToken = await mint({
    iss: "https://accounts.google.com",
    aud: env.GOOGLE_CLIENT_ID,
    exp: 1735203600,
    nonce: "nonce-123",
    sub: "google-sub-1",
    email: "student@example.com",
    email_verified: true,
    name: "Saksham",
  });
  const ok = await verifyGoogleIdToken(validToken, env.GOOGLE_CLIENT_ID, "nonce-123", 1735200000, jwksFetcher);
  assert.equal(ok?.email, "student@example.com");

  // Reject wrong nonce, wrong aud, unverified email, and tampered payload
  assert.equal(await verifyGoogleIdToken(validToken, env.GOOGLE_CLIENT_ID, "wrong-nonce", 1735200000, jwksFetcher), null);
  assert.equal(await verifyGoogleIdToken(validToken, "wrong-client", "nonce-123", 1735200000, jwksFetcher), null);
  const unverified = await mint({
    iss: "https://accounts.google.com",
    aud: env.GOOGLE_CLIENT_ID,
    exp: 1735203600,
    nonce: "nonce-123",
    sub: "google-sub-2",
    email: "unverified@example.com",
    email_verified: false,
  });
  assert.equal(await verifyGoogleIdToken(unverified, env.GOOGLE_CLIENT_ID, "nonce-123", 1735200000, jwksFetcher), null);
  const tampered = validToken.slice(0, -4) + "AAAA";
  assert.equal(await verifyGoogleIdToken(tampered, env.GOOGLE_CLIENT_ID, "nonce-123", 1735200000, jwksFetcher), null);
});
