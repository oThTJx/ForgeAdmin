import {
  clearSessionHint,
  markSessionHint,
} from "@/core/auth/session-hint";
import type { AdminApiClient } from "@/core/http/client";
import type {
  CaptchaChallenge,
  Identity,
  LoginAppOption,
  LoginResponse,
  LoginVars,
  MfaChallengeVars,
  WebAuthnAssertFinish,
  WebAuthnAssertOptions,
} from "@/core/platform/types";

const ME_TTL_MS = 3_000;

/** Minimal client surface used by shell auth helpers. */
export type AuthHttpClient = Pick<
  AdminApiClient,
  "get" | "post" | "del" | "clearInflight" | "resetUnauthorizedLatch"
>;

export type AuthApi = ReturnType<typeof createAuthApi>;

/**
 * Canonical auth surface. Session lives in the HttpOnly `forge_session` cookie;
 * no tokens are stored client-side except the chosen entry name.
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
    apps: () =>
      client.get<{
        data: LoginAppOption[];
        app_key?: string | null;
        app_selection_required?: boolean;
      }>("/admin/apps"),
    bindApp: (app_key: string) =>
      client.post<{ ok: boolean; app_key: string; home_path?: string | null }>(
        "/admin/session/app",
        { app_key },
      ),
    products: () =>
      client.get<{
        data: import("@/core/platform/types").ProductOption[];
        product_id?: string | null;
        product_selection_required?: boolean;
      }>("/admin/products/mine"),
    bindProduct: (product_id: string) =>
      client.post<{ ok: boolean; product_id: string; home_path?: string | null }>(
        "/admin/session/product",
        { product_id },
      ),
    loginConfig: () => client.get<{ captcha_required: boolean }>("/auth/login-config"),
    captcha: () => client.get<CaptchaChallenge>("/auth/captcha"),
    async login(vars: LoginVars) {
      const res = await client.post<LoginResponse>("/auth/login", {
        username: vars.username,
        password: vars.password,
        entry: vars.entry || undefined,
        captcha_id: vars.captcha_id,
        captcha_code: vars.captcha_code,
        tenant_id: vars.tenant_id,
        global: vars.global ?? false,
      });
      if (res.mfa_required || res.tenant_selection_required) {
        return res;
      }
      if (vars.entry) {
        try {
          localStorage.setItem("forge_entry", vars.entry);
        } catch {
          /* private mode */
        }
      }
      invalidateMe();
      client.resetUnauthorizedLatch();
      markSessionHint();
      return res;
    },
    async mfaChallenge(vars: MfaChallengeVars) {
      const res = await client.post<LoginResponse>("/auth/mfa/challenge", {
        pending_token: vars.pending_token,
        code: vars.code,
        recovery_code: vars.recovery_code,
      });
      invalidateMe();
      client.resetUnauthorizedLatch();
      markSessionHint();
      return res;
    },
    webauthnAssertBegin: (pending_token: string) =>
      client.post<WebAuthnAssertOptions>("/auth/mfa/webauthn/assert/begin", {
        pending_token,
      }),
    async webauthnAssertFinish(body: WebAuthnAssertFinish) {
      const res = await client.post<LoginResponse>(
        "/auth/mfa/webauthn/assert/finish",
        body,
      );
      invalidateMe();
      client.resetUnauthorizedLatch();
      markSessionHint();
      return res;
    },
    mfaStatus: () =>
      client.get<{
        totp: boolean;
        webauthn_count: number;
        webauthn?: Array<{ id: string; sign_count?: number; origin?: string }>;
      }>("/auth/mfa/status"),
    totpEnroll: () =>
      client.post<{ otpauth_uri: string; recovery_codes: string[]; pending: boolean }>(
        "/auth/mfa/totp/enroll",
      ),
    totpConfirm: (code: string) =>
      client.post<{ ok: boolean; enabled: boolean }>("/auth/mfa/totp/confirm", { code }),
    totpDisable: (body: { password?: string; code?: string }) =>
      client.post<{ ok: boolean }>("/auth/mfa/totp/disable", body),
    webauthnRegisterSoft: () =>
      client.post<{ ok: boolean; id: string; soft?: boolean }>("/auth/mfa/webauthn/register/soft"),
    webauthnRevoke: (id: string) =>
      client.del<{ ok: boolean }>(`/auth/mfa/webauthn/${encodeURIComponent(id)}`),
    listApiKeys: () =>
      client.get<{
        data: Array<{
          id: string;
          actor: string;
          scopes: string[];
          expires_at?: number | null;
          last_used_at?: number | null;
        }>;
      }>("/admin/security/api-keys"),
    issueApiKey: (body: {
      scopes: string[];
      expires_at?: number;
      inherit_permissions?: boolean;
    }) =>
      client.post<{
        plaintext: string;
        warning?: string | null;
        data: { id: string; scopes: string[]; expires_at?: number | null };
      }>("/admin/security/api-keys", body),
    revokeApiKey: (id: string) => client.del<{ ok: boolean }>(`/admin/security/api-keys/${id}`),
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
        clearSessionHint();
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
    /** Verify password without rotating the session (lock screen). */
    reauth: (password: string) =>
      client.post<{ ok: boolean }>("/auth/reauth", { password }),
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
