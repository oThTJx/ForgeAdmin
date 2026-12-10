import type { AdminApiClient } from "@/core/http/client";

export type AccessProvider = ReturnType<typeof createAccessProvider>;

export function createAccessProvider(client: AdminApiClient) {
  const cache = new Map<string, boolean>();

  function key(resource: string, action: string) {
    return `${resource}:${action}`;
  }

  async function can(resource: string, action: string): Promise<boolean> {
    const mapped = action === "edit" ? "update" : action;
    const cacheKey = key(resource, mapped);
    if (cache.has(cacheKey)) return cache.get(cacheKey)!;
    try {
      const res = await client.get<{ can: boolean }>(
        `/admin/access?resource=${encodeURIComponent(resource)}&action=${encodeURIComponent(mapped)}`,
      );
      cache.set(cacheKey, Boolean(res.can));
      return Boolean(res.can);
    } catch {
      cache.set(cacheKey, false);
      return false;
    }
  }

  async function canPermission(permission: string): Promise<boolean> {
    const cacheKey = `perm:${permission}`;
    if (cache.has(cacheKey)) return cache.get(cacheKey)!;
    try {
      const res = await client.get<{ can: boolean }>(
        `/admin/access?permission=${encodeURIComponent(permission)}`,
      );
      cache.set(cacheKey, Boolean(res.can));
      return Boolean(res.can);
    } catch {
      cache.set(cacheKey, false);
      return false;
    }
  }

  function invalidate() {
    cache.clear();
  }

  return { can, canPermission, invalidate };
}
