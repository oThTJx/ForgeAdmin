import {
  createAdminApi,
  createApiClient,
  createAuthApi,
  detectLocale,
  translate,
  type Locale,
} from "@forge/admin-core";

const env = (import.meta as unknown as { env?: { VITE_API_URL?: string } }).env;
export const API_URL = (env?.VITE_API_URL?.replace(/\/$/, "") || "/api").replace(/\/$/, "");

let locale: Locale = detectLocale(localStorage);

export function setApiLocale(next: Locale) {
  locale = next;
}

export function apiLocale() {
  return locale;
}

export const client = createApiClient({
  baseUrl: API_URL,
  translate: (key, vars, fallback) => translate(locale, key, vars, fallback),
  onUnauthorized: () => window.dispatchEvent(new Event("forge:unauthorized")),
});

export const authApi = createAuthApi(client);
export const adminApi = createAdminApi(client);

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
