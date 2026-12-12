import type { AuthApi } from "@/core/auth/auth-api";
import type { Identity } from "@/core/platform/types";
import { isLocale } from "@/core/platform/types";
import i18n from "i18next";

export const IDENTITY_QUERY_KEY = ["identity"] as const;

export const IDENTITY_STALE_TIME_MS = 5 * 60_000;

/** Shell identity adds the resolved display name used by chrome surfaces. */
export type ShellIdentity = Identity & { displayName: string };

let boundAuthApi: AuthApi | null = null;

/** Host binds the live AuthApi once at boot (`runtime/forge-client`). */
export function bindIdentityAuthApi(api: AuthApi) {
  boundAuthApi = api;
}

function authApi(): AuthApi {
  if (!boundAuthApi) {
    throw new Error("identity auth API is not bound");
  }
  return boundAuthApi;
}

export async function syncLocale(me: Identity) {
  if (!isLocale(me.locale)) return;
  await i18n.changeLanguage(me.locale);
}

export async function loadShellIdentity(): Promise<ShellIdentity> {
  const me = await authApi().me();
  await syncLocale(me);
  return {
    ...me,
    id: me.id ?? "me",
    displayName: me.display_name ?? me.username ?? "user",
  };
}

export function invalidateBoundMe() {
  boundAuthApi?.invalidateMe();
}
