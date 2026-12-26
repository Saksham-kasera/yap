import type { AuthPrincipal, Permission, UserRole } from "./types.ts";

const ROLE_ORDER: Record<UserRole, number> = {
  viewer: 0,
  member: 1,
  pro: 2,
  admin: 3,
};

export function isValidRole(value: unknown): value is UserRole {
  return value === "viewer" || value === "member" || value === "pro" || value === "admin";
}

export function roleRank(role: UserRole): number {
  return ROLE_ORDER[role];
}

export function hasPermission(role: UserRole, permission: Permission): boolean {
  switch (permission) {
    case "health:read":
    case "flags:read":
    case "profile:read":
      return true;
    case "keys:manage_own":
    case "dictate:stt":
    case "dictate:cleanup":
    case "profile:delete_own":
      return roleRank(role) >= roleRank("member");
    case "dictate:high_accuracy":
    case "dictate:edit_mode":
      return roleRank(role) >= roleRank("pro");
    case "flags:write":
    case "users:list":
    case "users:set_role":
    case "audit:read":
      return role === "admin";
  }
}

export function requirePermission(
  principal: AuthPrincipal | null,
  permission: Permission,
): { ok: true; principal: AuthPrincipal } | { ok: false; status: 401 | 403; code: string; message: string } {
  if (!principal) {
    return {
      ok: false,
      status: 401,
      code: "unauthorized",
      message: "Authentication required.",
    };
  }
  if (!hasPermission(principal.role, permission)) {
    return {
      ok: false,
      status: 403,
      code: "forbidden",
      message: "Your role does not permit this action.",
    };
  }
  return { ok: true, principal };
}
