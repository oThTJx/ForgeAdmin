import { describe, expect, it, vi } from "vitest";
import { createAdminApiClient } from "@/core/http/client";
import { AdminApiError } from "@/core/http/errors";
import { newIdempotencyKey } from "@/core/http/idempotency";

function mockFetch(
  handler: (
    input: RequestInfo | URL,
    init?: RequestInit,
  ) => Promise<Response>,
) {
  return vi.fn(handler);
}

describe("AdminApiClient", () => {
  it("sends credentials: include", async () => {
    const fetchImpl = mockFetch(async () =>
      new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    await client.get("/admin/meta");
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const init = fetchImpl.mock.calls[0]?.[1];
    expect(init?.credentials).toBe("include");
  });

  it("invokes onUnauthorized once for repeated 401s", async () => {
    const onUnauthorized = vi.fn();
    const fetchImpl = mockFetch(async () =>
      new Response(JSON.stringify({ code: "unauthorized", error: "nope" }), {
        status: 401,
        headers: { "content-type": "application/json" },
      }),
    );
    const client = createAdminApiClient({
      baseUrl: "/api",
      fetchImpl,
      onUnauthorized,
    });
    await expect(client.get("/auth/me")).rejects.toBeInstanceOf(AdminApiError);
    await expect(client.get("/auth/me")).rejects.toBeInstanceOf(AdminApiError);
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });

  it("does not treat invalid_credentials as session expiry", async () => {
    const onUnauthorized = vi.fn();
    const fetchImpl = mockFetch(async () =>
      new Response(
        JSON.stringify({
          code: "invalid_credentials",
          error: "invalid credentials",
          message: "invalid credentials",
        }),
        {
          status: 401,
          headers: { "content-type": "application/json" },
        },
      ),
    );
    const client = createAdminApiClient({
      baseUrl: "/api",
      fetchImpl,
      onUnauthorized,
      translate: (key, _vars, fallback) =>
        key === "errors.invalid_credentials"
          ? "Incorrect username or password"
          : (fallback ?? key),
    });
    try {
      await client.post("/auth/login", { username: "a", password: "b" });
      expect.fail("expected throw");
    } catch (err) {
      expect(err).toBeInstanceOf(AdminApiError);
      const apiErr = err as AdminApiError;
      expect(apiErr.status).toBe(401);
      expect(apiErr.code).toBe("invalid_credentials");
      expect(apiErr.message).toBe("Incorrect username or password");
    }
    expect(onUnauthorized).not.toHaveBeenCalled();
  });

  it("maps error envelopes to AdminApiError", async () => {
    const fetchImpl = mockFetch(async () =>
      new Response(JSON.stringify({ code: "forbidden", error: "denied" }), {
        status: 403,
        headers: { "content-type": "application/json" },
      }),
    );
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    try {
      await client.get("/admin/secret");
      expect.fail("expected throw");
    } catch (err) {
      expect(err).toBeInstanceOf(AdminApiError);
      const apiErr = err as AdminApiError;
      expect(apiErr.status).toBe(403);
      expect(apiErr.code).toBe("forbidden");
      expect(apiErr.message).toBe("denied");
    }
  });

  it("adds supplied idempotency key on writes", async () => {
    const fetchImpl = mockFetch(async () =>
      new Response(JSON.stringify({ data: {} }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const key = newIdempotencyKey();
    await client.post("/admin/orders", { title: "x" }, { idempotencyKey: key });
    const init = fetchImpl.mock.calls[0]?.[1];
    const headers = new Headers(init?.headers);
    expect(headers.get("Idempotency-Key")).toBe(key);
  });
});
