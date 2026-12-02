import type { AdminApiClient } from "../http/client";
import type {
  CaptchaChallenge,
  Identity,
  LoginResponse,
  LoginVars,
} from "./types";

const ME_TTL_MS = 3_000;

/** Minimal client surface used by shell auth helpers. */
export type AuthHttpClient = Pick<
  AdminApiClient,
  "get" | "post" | "clearInflight" | "resetUnauthorizedLatch"
>;

export type AuthApi = ReturnType<typeof createAuthApi>;

/**
 * Shared auth surface for shells. Session lives in the HttpOnly `forge_session`
 * cookie; no tokens are stored client-side except the chosen entry name.
 *
 * Prefer `createAuthProvider` for new code; this keeps the historic shell API
 * (`invalidateMe`, captcha `image_base64`, locale / password helpers).
 */
export function createAuthApi(client: AuthHttpClient) {
  let meCache: { at: number; value: Identity } | null = null;

  function invalidateMe() {
    meCache = null;
    client.clearInflight();
  }

  async function me(force = false): Promise<Identity> {
    const now = Date.now();
    if (!force && meCache && now - meCache.at < ME_TTL_MS) return meCache.value;
    const value = await client.get<Identity>("/auth/me");
    meCache = { at: Date.now(), value };
    return value;
  }

  return {
    loginConfig: () => client.get<{ captcha_required: boolean }>("/auth/login-config"),
    captcha: () => client.get<CaptchaChallenge>("/auth/captcha"),
    async login(vars: LoginVars) {
      const res = await client.post<LoginResponse>("/auth/login", {
        username: vars.username,
        password: vars.password,
        entry: vars.entry || undefined,
        captcha_id: vars.captcha_id,
        captcha_code: vars.captcha_code,
      });
      if (vars.entry) {
        try {
          localStorage.setItem("forge_entry", vars.entry);
        } catch {
          /* private mode */
        }
      }
      invalidateMe();
      client.resetUnauthorizedLatch();
      return res;
    },
    async logout() {
      try {
        await client.post<{ ok: boolean }>("/auth/logout");
      } catch {
        /* logout is best-effort */
      } finally {
        try {
          localStorage.removeItem("forge_entry");
        } catch {
          /* private mode */
        }
        invalidateMe();
        client.resetUnauthorizedLatch();
      }
    },
    me,
    invalidateMe,
    changePassword: (oldPassword: string, newPassword: string) =>
      client.post<{ ok: boolean }>("/auth/change-password", {
        old_password: oldPassword,
        new_password: newPassword,
      }),
    setLocale: (locale: string) => client.post<{ ok: boolean }>("/auth/locale", { locale }),
  };
}

/** `GET /admin/access?resource=&action=` (edit → update). */
export async function checkAccess(
  client: Pick<AdminApiClient, "get">,
  resource: string,
  action: string,
): Promise<boolean> {
  const mapped = action === "edit" ? "update" : action;
  try {
    const res = await client.get<{ can: boolean }>(
      `/admin/access?resource=${encodeURIComponent(resource)}&action=${encodeURIComponent(mapped)}`,
    );
    return Boolean(res.can);
  } catch {
    return false;
  }
}

/** `GET /admin/access?permission=<code>` */
export async function checkPermission(
  client: Pick<AdminApiClient, "get">,
  permission: string,
): Promise<boolean> {
  try {
    const res = await client.get<{ can: boolean }>(
      `/admin/access?permission=${encodeURIComponent(permission)}`,
    );
    return Boolean(res.can);
  } catch {
    return false;
  }
}
