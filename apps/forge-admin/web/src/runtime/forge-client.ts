import { createAuthApi } from "@/core/auth/auth-api";
import { createAdminApi } from "@/core/http/admin-api";
import { createMallApi } from "@/core/http/mall-api";
import { createCmsApi } from "@/core/http/cms-api";
import { createDistributionApi } from "@/core/http/distribution-api";
import { createAdminApiClient as createApiClient } from "@/core/http/client";
import { bindIdentityAuthApi } from "@/core/auth/identity-query";
import { bindCrudComponentKeys, bindCrudHttp } from "@/core/crud/http";
import i18n from "@/core/i18n";
import { shellManifest } from "@/runtime/manifest";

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
bindIdentityAuthApi(authApi);
bindCrudHttp(client);
bindCrudComponentKeys([...shellManifest.componentKeys]);
export const adminApi = createAdminApi(client, async () => {
  const me = await authApi.me();
  if (me.scope === "control") return "deployment";
  if (me.scope === "product") return "tenant_product";
  if (me.scope === "tenant_base") return "tenant";
  return me.domain === "platform" ? "deployment" : "tenant";
});
export const mallApi = createMallApi(client);
export const cmsApi = createCmsApi(client);
export const distributionApi = createDistributionApi(client);
