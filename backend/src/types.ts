export type UserRole = "viewer" | "member" | "pro" | "admin";

export type Permission =
  | "health:read"
  | "flags:read"
  | "profile:read"
  | "keys:manage_own"
  | "dictate:stt"
  | "dictate:cleanup"
  | "profile:delete_own"
  | "dictate:high_accuracy"
  | "dictate:edit_mode"
  | "flags:write"
  | "users:list"
  | "users:set_role"
  | "audit:read";

export interface UserRecord {
  id: string;
  google_sub: string;
  email: string;
  display_name: string;
  role: UserRole;
  disabled: number;
  created_at: number;
  last_login_at: number;
}

export interface ApiKeyRecord {
  id: string;
  user_id: string;
  label: string;
  key_prefix: string;
  key_hash: string;
  created_at: number;
  last_used_at: number | null;
  expires_at: number | null;
  revoked_at: number | null;
}

export interface PublicApiKeyDto {
  id: string;
  label: string;
  key_prefix: string;
  created_at: number;
  last_used_at: number | null;
  expires_at: number | null;
  revoked_at: number | null;
}

export interface FeatureFlagRow {
  key: string;
  enabled: number;
  min_role: UserRole;
  rollout_pct: number;
  description: string;
  updated_at: number;
}

export interface AuthPrincipal {
  userId: string;
  email: string;
  displayName: string;
  role: UserRole;
  authMethod: "session" | "api_key";
  apiKeyId?: string;
}

export interface D1PreparedStatementLike {
  bind(...values: unknown[]): D1PreparedStatementLike;
  first<T = Record<string, unknown>>(): Promise<T | null>;
  all<T = Record<string, unknown>>(): Promise<{ results: T[] }>;
  run(): Promise<{ success: boolean; meta?: { changes?: number } }>;
}

export interface D1DatabaseLike {
  prepare(query: string): D1PreparedStatementLike;
}

export interface ExecutionContextLike {
  waitUntil(promise: Promise<unknown>): void;
}

export interface WorkerEnv {
  DB: D1DatabaseLike;
  APP_NAME: string;
  APP_VERSION: string;
  GROQ_UPSTREAM_BASE_URL: string;
  GOOGLE_REDIRECT_URI: string;
  CORS_ALLOWED_ORIGINS?: string;
  ADMIN_BOOTSTRAP_EMAILS?: string;
  // Secrets (injected via `wrangler secret put` — never in source/config):
  GROQ_API_KEY: string;
  GOOGLE_CLIENT_ID: string;
  GOOGLE_CLIENT_SECRET: string;
  SESSION_SIGNING_SECRET: string;
  API_KEY_PEPPER: string;
}

export interface GoogleJwksFetcher {
  (): Promise<{ keys: JsonWebKeyWithKid[] }>;
}

export interface JsonWebKeyWithKid extends JsonWebKey {
  kid?: string;
  alg?: string;
  use?: string;
}

export interface WorkerDeps {
  fetchImpl?: typeof fetch;
  googleJwksFetcher?: GoogleJwksFetcher;
  nowSecs?: () => number;
}
