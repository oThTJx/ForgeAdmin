import { describe, expect, it, vi } from "vitest";
import { createAccessProvider } from "@/core/access/access";
import { createAuthProvider } from "@/core/auth/provider";
import { createAdminApiClient } from "@/core/http/client";
import { dictionaries } from "@/core/platform/i18n";
import { crudResources, filterableColumns, tableColumns, usersResource, rolesResource, ordersResource, crmCustomersResource } from "@/core/resources/resource-registry";
import { createAdminResourceRuntime } from "@/core/resources/runtime";

function lookup(dict: unknown, key: string): unknown {
  return key.split(".").reduce<unknown>((node, part) => {
    if (node && typeof node === "object" && part in (node as Record<string, unknown>)) {
      return (node as Record<string, unknown>)[part];
    }
    return undefined;
  }, dict);
}

describe("admin resource presentation metadata", () => {
  it("keeps explicit labels when a schema id has a menu alias", () => {
    const userFields = new Map(
      usersResource.columns.map((column) => [column.key, column.labelKey]),
    );
    const roleFields = new Map(
      rolesResource.columns.map((column) => [column.key, column.labelKey]),
    );
    const customerFields = new Map(
      crmCustomersResource.columns.map((column) => [column.key, column.labelKey]),
    );

    expect(userFields.get("dept_id")).toBe("users.dept");
    expect(userFields.get("role_ids")).toBe("users.roles");
    expect(roleFields.get("menu_ids")).toBe("roles.grants");
    expect(customerFields.get("owner_id")).toBe("crm.owner");
  });

  it("keeps schema identity separate from menu aliases", () => {
    expect(ordersResource.key).toBe("biz.orders");
    expect(ordersResource.schemaId).toBe("orders");
    expect(crudResources["biz.crm.customers"].schemaId).toBe("customers");
  });

  it("carries readable relation metadata into the CRUD surface", () => {
    expect(crmCustomersResource.relations.map((relation) => relation.name)).toEqual([
      "activities",
      "contacts",
      "opportunities",
    ]);
  });

  it("does not expose internal storage fields as table or filter columns", () => {
    for (const resource of [usersResource, rolesResource, ordersResource, crmCustomersResource]) {
      const tableKeys = tableColumns(resource).map((column) => column.key);
      const filterKeys = filterableColumns(resource).map((column) => column.key);
      expect(tableKeys).not.toContain("id");
      expect(tableKeys).not.toContain("version");
      expect(tableKeys).not.toContain("deleted");
      expect(filterKeys).not.toContain("id");
      expect(filterKeys).not.toContain("version");
      expect(filterKeys).not.toContain("deleted");
    }
  });

  it("has translated labels for every visible table column after alias mapping", () => {
    const missing: string[] = [];
    for (const resource of Object.values(crudResources)) {
      // Menus use a dedicated admin page; schema resource is authz-only.
      if (resource.schemaId === "system.menus" || resource.key === "system.menus") {
        expect(tableColumns(resource)).toEqual([]);
        continue;
      }
      for (const column of tableColumns(resource)) {
        if (!column.labelKey) continue;
        for (const locale of ["zh-CN", "en-US"] as const) {
          if (typeof lookup(dictionaries[locale], column.labelKey) !== "string") {
            missing.push(`${resource.key}.${column.key}:${locale}:${column.labelKey}`);
          }
        }
      }
    }
    expect(missing).toEqual([]);
  });
});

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
