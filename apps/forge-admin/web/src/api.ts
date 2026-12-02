import { client } from "./forge-client";

export { API_URL } from "./forge-client";
export type { MenuNode } from "@forge/admin-core";

/**
 * Compatibility shim over the shared client for pages that still pass raw
 * `RequestInit` objects. New code should use `adminApi` / `authApi`.
 */
export function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  return client.request<T>(path, {
    method: init.method as
      | "GET"
      | "HEAD"
      | "POST"
      | "PUT"
      | "PATCH"
      | "DELETE"
      | undefined,
    body: init.body as string | undefined,
    headers: init.headers as Record<string, string> | undefined,
    signal: init.signal ?? undefined,
  });
}

export const apiBlob = client.blob;
export const clearApiInflight = client.clearInflight;
