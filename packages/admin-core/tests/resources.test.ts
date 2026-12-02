import { describe, expect, it, vi } from "vitest";
import {
  createAdminApiClient,
  createAdminResourceRuntime,
  createAuthProvider,
  createAccessProvider,
} from "../src/index";

describe("resource runtime + cache invalidation", () => {
  it("omits inaccessible relation targets from metadata payloads", async () => {
    const fetchImpl = vi.fn(async () =>
      new Response(
        JSON.stringify({
          schema_version: 1,
          checksum: "abc",
          resources: [
            {
              id: "orders",
              owner_id: "",
              access_permission: "orders.access",
              fields: [],
              views: { list: [], create: [], edit: [], detail: [] },
              filters: [],
              relations: [],
              actions: [],
              import_fields: [],
              export_fields: [],
            },
          ],
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      ),
    );
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const runtime = createAdminResourceRuntime(client);
    const orders = await runtime.getResource("orders");
    expect(orders?.relations).toEqual([]);
  });

  it("invalidates auth and access caches on permission change", async () => {
    let calls = 0;
    const fetchImpl = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      calls += 1;
      if (url.includes("/auth/me")) {
        return new Response(
          JSON.stringify({ id: "u1", permissions: [`p${calls}`] }),
          { status: 200, headers: { "content-type": "application/json" } },
        );
      }
      return new Response(JSON.stringify({ can: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const auth = createAuthProvider(client);
    const access = createAccessProvider(client);

    const first = await auth.me();
    await access.can("orders", "list");
    expect(first.permissions).toEqual(["p1"]);

    auth.onPermissionChange();
    access.invalidate();

    const second = await auth.me();
    await access.can("orders", "list");
    expect(second.permissions).toEqual(["p3"]);
  });
});
