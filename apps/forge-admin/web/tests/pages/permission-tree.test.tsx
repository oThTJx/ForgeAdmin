import { describe, expect, it } from "vitest";
import { hasPermission } from "@/core/resources/resource-registry";
import { buildRoleTree } from "@/pages/crud/role-tree";

describe("hasPermission", () => {
  it("supports prefix wildcards", () => {
    expect(hasPermission(["system.*"], "system.user", "access")).toBe(true);
    expect(hasPermission(["*"], "orders", "delete")).toBe(true);
    expect(hasPermission(["system.user.*"], "system.user", "access")).toBe(true);
    expect(hasPermission(["system.*"], "sysuser", "access")).toBe(false);
    expect(hasPermission(["system.user.access"], "system.user", "access")).toBe(true);
    expect(hasPermission([], "orders", "access")).toBe(false);
  });
});

describe("buildRoleTree", () => {
  it("keeps buttons as checkable leaves and dirs as parents", () => {
    const rows = [
      {
        id: "orders",
        parent_id: null,
        menu_type: "menu",
        title: "Orders",
        permission: "orders.access",
        sort: 1,
      },
      {
        id: "button:orders.create",
        parent_id: "orders",
        menu_type: "button",
        title: "Create",
        permission: "orders.create",
        sort: 2,
      },
    ];
    const tree = buildRoleTree(rows as never, "zh-CN");
    expect(tree[0].key).toBe("orders");
    expect(tree[0].children?.[0].key).toBe("button:orders.create");
    // Buttons render their permission code as a badge so the grant is auditable.
    expect(JSON.stringify(tree[0].children?.[0].title)).toContain("orders.create");
  });

  it("localizes titles and orders siblings by sort then id", () => {
    const rows = [
      {
        id: "b",
        parent_id: "system",
        menu_type: "menu",
        title: "B",
        title_i18n: { "zh-CN": "乙", "en-US": "B" },
        sort: 2,
      },
      { id: "system", parent_id: null, menu_type: "dir", title: "系统", sort: 1 },
      { id: "a", parent_id: "system", menu_type: "menu", title: "A", sort: 1 },
    ];
    const tree = buildRoleTree(rows as never, "zh-CN");
    expect(tree).toHaveLength(1);
    expect(tree[0].title).toBe("系统");
    expect(tree[0].children?.map((child) => child.key)).toEqual(["a", "b"]);
  });
});