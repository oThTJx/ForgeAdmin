import { createAdminApi, createApiClient, createAuthApi } from "@/admin";
import i18n from "@/core/i18n";

/** Prefer Vite/nginx proxy (`/api` → :3020). Override with absolute `VITE_API_URL`. */
export const API_URL = (
  import.meta.env.VITE_API_URL?.replace(/\/$/, "") || "/api"
).replace(/\/$/, "");

export const client = createApiClient({
  baseUrl: API_URL,
  translate: (key, vars, fallback) =>
    i18n.t(key, { ...(vars ?? {}), defaultValue: fallback ?? key }),
});

export const authApi = createAuthApi(client);
export const adminApi = createAdminApi(client);
