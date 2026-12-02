import {
  AdminApiError,
  createAccessProvider,
  createAdminApiClient,
  createAdminResourceRuntime,
  createAuthProvider,
} from "@forge/admin-core";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import {
  AdminProvider,
  createRefineAccessProvider,
  createRefineAuthProvider,
  createRefineDataProvider,
  useAdminAction,
  useAdminResource,
} from "../src/index";

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

describe("createRefineDataProvider", () => {
  it("lists with pagination and nested filters", async () => {
    const fetchImpl = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      expect(url).toContain("/admin/orders?");
      expect(url).toContain("_start=10");
      expect(url).toContain("_end=20");
      expect(url).toContain("filters%5B0%5D%5Bfield%5D=title");
      expect(url).toContain("filters%5B0%5D%5Boperator%5D=contains");
      return jsonResponse({ data: [{ id: "1" }], total: 1 });
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const provider = createRefineDataProvider(client);
    const result = await provider.getList({
      resource: "orders",
      pagination: { current: 2, pageSize: 10 },
      filters: [{ field: "title", operator: "contains", value: "acme" }],
      sorters: [{ field: "created_at", order: "desc" }],
    });
    expect(result.total).toBe(1);
    expect(result.data).toEqual([{ id: "1" }]);
  });

  it("invokes custom record actions with idempotency", async () => {
    const fetchImpl = vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
      expect(init?.method).toBe("POST");
      const headers = new Headers(init?.headers);
      expect(headers.get("Idempotency-Key")).toBe("fixed-key");
      return jsonResponse({ data: { published: true } });
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const provider = createRefineDataProvider(client);
    const result = await provider.custom({
      url: "/admin/orders/o1/actions/publish",
      method: "post",
      payload: {},
      meta: { idempotencyKey: "fixed-key" },
    });
    expect(result.data).toEqual({ data: { published: true } });
  });

  it("surfaces 401 through AdminApiError and onUnauthorized once", async () => {
    const onUnauthorized = vi.fn();
    const fetchImpl = vi.fn(async () =>
      jsonResponse({ code: "unauthorized", error: "nope" }, 401),
    );
    const client = createAdminApiClient({
      baseUrl: "/api",
      fetchImpl,
      onUnauthorized,
    });
    const provider = createRefineDataProvider(client);
    await expect(
      provider.getOne({ resource: "orders", id: "1" }),
    ).rejects.toBeInstanceOf(AdminApiError);
    await expect(
      provider.getOne({ resource: "orders", id: "2" }),
    ).rejects.toBeInstanceOf(AdminApiError);
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });
});

describe("createRefineAuthProvider", () => {
  it("logs in and returns identity", async () => {
    const fetchImpl = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith("/auth/login")) return jsonResponse({ ok: true });
      if (url.endsWith("/auth/me")) {
        return jsonResponse({
          id: "u1",
          username: "alice",
          permissions: ["orders.access"],
        });
      }
      return jsonResponse({}, 404);
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const auth = createAuthProvider(client);
    const provider = createRefineAuthProvider(auth);
    const login = await provider.login({
      username: "alice",
      password: "secret",
    });
    expect(login.success).toBe(true);
    const identity = await provider.getIdentity();
    expect(identity.name).toBe("alice");
  });
});

describe("createRefineAccessProvider", () => {
  it("maps edit to update and returns can", async () => {
    const fetchImpl = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      expect(url).toContain("action=update");
      return jsonResponse({ can: true });
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const access = createAccessProvider(client);
    const provider = createRefineAccessProvider(access);
    const result = await provider.can({ resource: "orders", action: "edit" });
    expect(result.can).toBe(true);
  });
});

describe("AdminProvider hooks", () => {
  it("exposes resource metadata and action invoke", async () => {
    const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith("/admin/meta")) {
        return jsonResponse({
          schema_version: 1,
          checksum: "abc",
          resources: [
            {
              id: "orders",
              owner_id: "forge.extension.orders",
              access_permission: "orders.access",
              fields: [],
              views: { list: ["title"], create: [], edit: [], detail: [] },
              filters: [],
              relations: [],
              actions: [
                {
                  name: "publish",
                  kind: "record",
                  visible: true,
                  accessible: true,
                  confirm: false,
                  require_audit: false,
                  require_idempotency: true,
                },
              ],
              import_fields: [],
              export_fields: [],
            },
          ],
        });
      }
      if (url.includes("/actions/publish")) {
        expect(init?.method).toBe("POST");
        return jsonResponse({ data: { published: true } });
      }
      return jsonResponse({}, 404);
    });

    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <AdminProvider client={client}>{children}</AdminProvider>
    );

    const resourceHook = renderHook(() => useAdminResource("orders"), {
      wrapper,
    });
    await waitFor(() => expect(resourceHook.result.current.loading).toBe(false));
    expect(resourceHook.result.current.resource?.id).toBe("orders");

    const actionHook = renderHook(() => useAdminAction("orders", "publish"), {
      wrapper,
    });
    await waitFor(() => expect(actionHook.result.current.loading).toBe(false));
    expect(actionHook.result.current.action?.accessible).toBe(true);

    const out = await actionHook.result.current.invoke(
      {},
      { recordId: "o1", idempotencyKey: "k1" },
    );
    expect(out).toEqual({ data: { published: true } });
  });

  it("loads resource runtime for access checks via shared client", async () => {
    const fetchImpl = vi.fn(async () => jsonResponse({ can: false }));
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const access = createAccessProvider(client);
    const resources = createAdminResourceRuntime(client);
    expect(resources).toBeTruthy();
    expect(await access.can("orders", "delete")).toBe(false);
  });
});
