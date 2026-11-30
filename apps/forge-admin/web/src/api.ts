/** Prefer Vite proxy (`/api` → :3020). Override with absolute `VITE_API_URL` if needed. */
export const API_URL = (
  import.meta.env.VITE_API_URL?.replace(/\/$/, "") || "/api"
).replace(/\/$/, "");

import i18n from "./i18n";

type HttpError = Error & { statusCode?: number; code?: string };

/** In-flight coalescing: identical GET/HEAD while pending share one network call.
 * Covers StrictMode double-effects and concurrent callers (check + getIdentity). */
const inflight = new Map<string, Promise<unknown>>();

function requestKey(path: string, init: RequestInit): string | null {
  const method = (init.method || "GET").toUpperCase();
  // Only coalesce idempotent reads; never merge writes.
  if (method !== "GET" && method !== "HEAD") return null;
  if (init.body) return null;
  return `${method} ${path}`;
}

async function rawApi<T>(path: string, init: RequestInit = {}): Promise<T> {
  const token = localStorage.getItem("forge_token");
  const headers = new Headers(init.headers);
  if (!headers.has("Content-Type") && init.body) {
    headers.set("Content-Type", "application/json");
  }
  if (token) headers.set("Authorization", `Bearer ${token}`);
  const res = await fetch(`${API_URL}${path}`, { ...init, headers });
  if (!res.ok) {
    let message = await res.text();
    let code: string | undefined;
    try {
      const body = JSON.parse(message) as { error?: string; code?: string };
      code = body.code;
      message = code
        ? i18n.t(`errors.${code}`, { defaultValue: body.error ?? code })
        : (body.error ?? message);
    } catch {
      /* keep raw text */
    }
    const err: HttpError = new Error(message || `HTTP ${res.status}`);
    err.statusCode = res.status;
    err.code = code;
    throw err;
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

export async function api<T>(
  path: string,
  init: RequestInit = {},
): Promise<T> {
  const key = requestKey(path, init);
  if (!key) return rawApi<T>(path, init);

  const existing = inflight.get(key);
  if (existing) return existing as Promise<T>;

  const promise = rawApi<T>(path, init).finally(() => {
    if (inflight.get(key) === promise) inflight.delete(key);
  });
  inflight.set(key, promise);
  return promise;
}

/** Fetch a binary resource (e.g. file download) with the bearer token. */
export async function apiBlob(path: string): Promise<Blob> {
  const token = localStorage.getItem("forge_token");
  const headers = new Headers();
  if (token) headers.set("Authorization", `Bearer ${token}`);
  const res = await fetch(`${API_URL}${path}`, { headers });
  if (!res.ok) {
    let message = await res.text();
    let code: string | undefined;
    try {
      const body = JSON.parse(message) as { error?: string; code?: string };
      code = body.code;
      message = code
        ? i18n.t(`errors.${code}`, { defaultValue: body.error ?? code })
        : (body.error ?? message);
    } catch {
      /* keep raw text */
    }
    const err = new Error(message || `HTTP ${res.status}`) as HttpError;
    err.statusCode = res.status;
    err.code = code;
    throw err;
  }
  return res.blob();
}

/** Drop coalesced / short-lived auth identity cache after login/logout. */
export function clearApiInflight() {
  inflight.clear();
}

export type MenuNode = {
  id: string;
  parent_id?: string | null;
  title: string;
  title_i18n?: Record<string, string> | null;
  path?: string | null;
  component_key?: string | null;
  permission?: string | null;
  menu_type: string;
  sort: number;
  children?: MenuNode[];
};
