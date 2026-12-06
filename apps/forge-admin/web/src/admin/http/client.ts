import { AdminApiError, mapErrorEnvelope } from "./errors";

export type TranslateFn = (
  key: string,
  vars?: Record<string, string | number>,
  fallback?: string,
) => string;

export type CreateAdminClientOptions = {
  baseUrl?: string;
  translate?: TranslateFn;
  fetchImpl?: typeof fetch;
  /** Invoked once per 401 so the shell can drop identity and return to login. */
  onUnauthorized?: () => void;
};

export type RequestOptions = {
  method?: "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  headers?: Record<string, string>;
  signal?: AbortSignal;
  /** RFC 4122-style idempotency key; server may replay cached success. */
  idempotencyKey?: string;
  /** Optional W3C/trace request id forwarded to the backend. */
  requestId?: string;
};

export type AdminApiClient = ReturnType<typeof createAdminApiClient>;

/**
 * Framework-neutral fetch wrapper.
 * - same-origin HttpOnly session cookie (`credentials: "include"`)
 * - GET/HEAD in-flight coalescing
 * - error envelope → `AdminApiError`
 */
export function createAdminApiClient(options: CreateAdminClientOptions = {}) {
  const baseUrl = (options.baseUrl ?? "/api").replace(/\/$/, "");
  const fetchImpl = options.fetchImpl ?? globalThis.fetch.bind(globalThis);
  let translate: TranslateFn | undefined = options.translate;
  let onUnauthorized = options.onUnauthorized;
  let unauthorizedNotified = false;

  const inflight = new Map<string, Promise<unknown>>();

  function setTranslate(fn: TranslateFn | undefined) {
    translate = fn;
  }

  function clearInflight() {
    inflight.clear();
  }

  function setUnauthorizedHandler(fn: (() => void) | undefined) {
    onUnauthorized = fn;
    unauthorizedNotified = false;
  }

  function notifyUnauthorized() {
    if (unauthorizedNotified) return;
    unauthorizedNotified = true;
    onUnauthorized?.();
  }

  function resetUnauthorizedLatch() {
    unauthorizedNotified = false;
  }

  function requestKey(path: string, init: RequestOptions): string | null {
    const method = (init.method ?? "GET").toUpperCase();
    if (method !== "GET" && method !== "HEAD") return null;
    if (init.body !== undefined) return null;
    return `${method} ${path}`;
  }

  async function parseFailure(res: Response): Promise<AdminApiError> {
    const text = await res.text().catch(() => "");
    return mapErrorEnvelope(res.status, text, (key, fallback) =>
      translate?.(key, undefined, fallback) ?? fallback ?? key,
    );
  }

  async function raw<T>(path: string, init: RequestOptions = {}): Promise<T> {
    const headers = new Headers(init.headers);
    let body: BodyInit | undefined;
    if (init.body !== undefined) {
      if (typeof init.body === "string" || init.body instanceof Blob) {
        body = init.body;
      } else {
        body = JSON.stringify(init.body);
        if (!headers.has("Content-Type")) {
          headers.set("Content-Type", "application/json");
        }
      }
    }
    if (init.idempotencyKey) {
      headers.set("Idempotency-Key", init.idempotencyKey);
    }
    if (init.requestId) {
      headers.set("X-Request-Id", init.requestId);
    }

    const res = await fetchImpl(`${baseUrl}${path}`, {
      method: init.method ?? "GET",
      headers,
      body,
      signal: init.signal,
      credentials: "include",
    });

    if (!res.ok) {
      const err = await parseFailure(res);
      // Credential failures are also HTTP 401; do not treat them as session expiry.
      if (res.status === 401 && err.code !== "invalid_credentials") {
        notifyUnauthorized();
      }
      throw err;
    }
    if (res.status === 204) return undefined as T;
    const type = res.headers.get("content-type") ?? "";
    if (!type.includes("application/json")) return (await res.text()) as T;
    return (await res.json()) as T;
  }

  function request<T>(path: string, init: RequestOptions = {}): Promise<T> {
    const key = requestKey(path, init);
    if (!key) return raw<T>(path, init);
    const pending = inflight.get(key);
    if (pending) return pending as Promise<T>;
    const promise = raw<T>(path, init).finally(() => {
      if (inflight.get(key) === promise) inflight.delete(key);
    });
    inflight.set(key, promise);
    return promise;
  }

  async function blob(path: string, init: RequestOptions = {}): Promise<Blob> {
    const headers = new Headers(init.headers);
    const res = await fetchImpl(`${baseUrl}${path}`, {
      method: init.method ?? "GET",
      headers,
      signal: init.signal,
      credentials: "include",
    });
    if (!res.ok) {
      const err = await parseFailure(res);
      if (res.status === 401 && err.code !== "invalid_credentials") {
        notifyUnauthorized();
      }
      throw err;
    }
    return res.blob();
  }

  return {
    baseUrl,
    request,
    get: <T>(path: string, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "GET" }),
    head: (path: string, init?: RequestOptions) =>
      request<void>(path, { ...init, method: "HEAD" }),
    post: <T>(path: string, body?: unknown, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "POST", body }),
    put: <T>(path: string, body?: unknown, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "PUT", body }),
    patch: <T>(path: string, body?: unknown, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "PATCH", body }),
    del: <T>(path: string, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "DELETE" }),
    blob,
    setTranslate,
    setUnauthorizedHandler,
    clearInflight,
    resetUnauthorizedLatch,
  };
}
