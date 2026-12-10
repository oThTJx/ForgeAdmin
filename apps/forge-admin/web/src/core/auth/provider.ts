import type { AdminApiClient } from "@/core/http/client";
import type { Identity, LoginVars } from "@/core/platform/types";

export type { Identity, LoginVars };

export type AuthProvider = ReturnType<typeof createAuthProvider>;

const ME_TTL_MS = 3_000;

/** Session lives in the HttpOnly cookie; client caches `/auth/me` briefly. */
export function createAuthProvider(client: AdminApiClient) {
  let meCache: { at: number; value: Identity } | null = null;

  function invalidate() {
    meCache = null;
    client.clearInflight();
  }

  function resetSessionGuards() {
    invalidate();
    // Allow a future 401 to notify again after explicit login/logout.
    client.resetUnauthorizedLatch();
  }

  async function me(force = false): Promise<Identity> {
    const now = Date.now();
    if (!force && meCache && now - meCache.at < ME_TTL_MS) return meCache.value;
    const value = await client.get<Identity>("/auth/me");
    meCache = { at: Date.now(), value };
    return value;
  }

  return {
    loginConfig: () =>
      client.get<{ captcha_required: boolean }>("/auth/login-config"),
    captcha: () =>
      client.get<{
        id: string;
        background_base64: string;
        piece_base64: string;
        piece_y: number;
        width: number;
        height: number;
        piece_size: number;
      }>("/auth/captcha"),
    async login(vars: LoginVars) {
      const res = await client.post<{ ok?: boolean }>("/auth/login", {
        username: vars.username,
        password: vars.password,
        entry: vars.entry || undefined,
        captcha_id: vars.captcha_id,
        captcha_code: vars.captcha_code,
      });
      resetSessionGuards();
      return res;
    },
    async logout() {
      try {
        await client.post<{ ok: boolean }>("/auth/logout");
      } catch {
        /* best-effort */
      } finally {
        resetSessionGuards();
      }
    },
    me,
    invalidate,
    /** Call when roles/permissions change so local caches drop. */
    onPermissionChange() {
      invalidate();
    },
  };
}
