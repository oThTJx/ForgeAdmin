import type { ErrorEnvelope } from "./types";

export type TranslateFn = (
  key: string,
  vars?: Record<string, string | number>,
  fallback?: string,
) => string;

export type ApiClientOptions = {
  baseUrl?: string;
  translate?: TranslateFn;
  fetchImpl?: typeof fetch;
  /** Invoked on any 401 so the shell can drop identity and return to login. */
  onUnauthorized?: () => void;
};

export type RequestOptions = {
  method?: "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  headers?: Record<string, string>;
  signal?: AbortSignal;
  /** RFC 4122-style idempotency key; server replays cached success for 24h. */
  idempotencyKey?: string;
};

export class ApiError extends Error {
  readonly status: number;
  readonly code?: string;
  readonly payload?: ErrorEnvelope;

  constructor(message: string, status: number, code?: string, payload?: ErrorEnvelope) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.payload = payload;
  }
}

export type ApiClient = ReturnType<typeof createApiClient>;

/**
 * Small fetch wrapper shared by every frontend shell.
 * - same-origin HttpOnly session cookie (`credentials: "include"`)
 * - GET/HEAD in-flight coalescing (StrictMode-safe)
 * - error envelope -> typed ApiError with localized message
 */
export function createApiClient(options: ApiClientOptions = {}) {
  const baseUrl = (options.baseUrl ?? "/api").replace(/\/$/, "");
  const fetchImpl = options.fetchImpl ?? globalThis.fetch.bind(globalThis);
  let translate: TranslateFn | undefined = options.translate;
  let onUnauthorized = options.onUnauthorized;

  const inflight = new Map<string, Promise<unknown>>();

  function setTranslate(fn: TranslateFn | undefined) {
    translate = fn;
  }

  function clearInflight() {
    inflight.clear();
  }

  function setUnauthorizedHandler(fn: (() => void) | undefined) {
    onUnauthorized = fn;
  }

  function requestKey(path: string, init: RequestOptions): string | null {
    const method = (init.method ?? "GET").toUpperCase();
    if (method !== "GET" && method !== "HEAD") return null;
    if (init.body !== undefined) return null;
    return `${method} ${path}`;
  }

  async function parseFailure(res: Response): Promise<ApiError> {
    const text = await res.text().catch(() => "");
    let payload: ErrorEnvelope | undefined;
    try {
      payload = text ? (JSON.parse(text) as ErrorEnvelope) : undefined;
    } catch {
      payload = undefined;
    }
    const code = payload?.code;
    const serverMessage = payload?.error ?? payload?.message;
    const message =
      (code && translate?.(`errors.${code}`, undefined, serverMessage)) ||
      serverMessage ||
      text ||
      `HTTP ${res.status}`;
    return new ApiError(message, res.status, code, payload);
  }

  async function raw<T>(path: string, init: RequestOptions = {}): Promise<T> {
    const headers = new Headers(init.headers);
    let body: BodyInit | undefined;
    if (init.body !== undefined) {
      if (typeof init.body === "string" || init.body instanceof Blob) {
        body = init.body;
      } else {
        body = JSON.stringify(init.body);
        if (!headers.has("Content-Type")) headers.set("Content-Type", "application/json");
      }
    }
    if (init.idempotencyKey) headers.set("Idempotency-Key", init.idempotencyKey);

    const res = await fetchImpl(`${baseUrl}${path}`, {
      method: init.method ?? "GET",
      headers,
      body,
      signal: init.signal,
      credentials: "include",
    });

    if (!res.ok) {
      if (res.status === 401) onUnauthorized?.();
      throw await parseFailure(res);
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

  return {
    baseUrl,
    request,
    get: <T>(path: string, init?: RequestOptions) => request<T>(path, { ...init, method: "GET" }),
    head: (path: string, init?: RequestOptions) => request<void>(path, { ...init, method: "HEAD" }),
    post: <T>(path: string, body?: unknown, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "POST", body }),
    put: <T>(path: string, body?: unknown, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "PUT", body }),
    patch: <T>(path: string, body?: unknown, init?: RequestOptions) =>
      request<T>(path, { ...init, method: "PATCH", body }),
    del: <T>(path: string, init?: RequestOptions) => request<T>(path, { ...init, method: "DELETE" }),
    async blob(path: string, init?: RequestOptions): Promise<Blob> {
      const headers = new Headers(init?.headers);
      const res = await fetchImpl(`${baseUrl}${path}`, {
        method: init?.method ?? "GET",
        headers,
        signal: init?.signal,
        credentials: "include",
      });
      if (!res.ok) {
        if (res.status === 401) onUnauthorized?.();
        throw await parseFailure(res);
      }
      return res.blob();
    },
    setTranslate,
    setUnauthorizedHandler,
    clearInflight,
  };
}

/** Build `_start/_end/_sort/_order/q` plus column filters for list endpoints. */
export function buildListQuery(query: {
  start?: number;
  limit?: number;
  q?: string;
  sort?: string;
  order?: "asc" | "desc";
  filters?: Record<string, string | number | boolean | undefined | null>;
}): string {
  const qs = new URLSearchParams();
  if (query.start != null) qs.set("_start", String(query.start));
  if (query.limit != null) qs.set("_end", String((query.start ?? 0) + query.limit));
  if (query.q) qs.set("q", query.q);
  if (query.sort) {
    qs.set("_sort", query.sort);
    qs.set("_order", query.order ?? "asc");
  }
  for (const [key, value] of Object.entries(query.filters ?? {})) {
    if (value === undefined || value === null || value === "") continue;
    qs.set(key, String(value));
  }
  const text = qs.toString();
  return text ? `?${text}` : "";
}

/** Generate a RFC 4122 v4-ish idempotency key for create/update retries. */
export function newIdempotencyKey(): string {
  const cryptoObj = globalThis.crypto;
  if (cryptoObj?.randomUUID) return cryptoObj.randomUUID();
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}
