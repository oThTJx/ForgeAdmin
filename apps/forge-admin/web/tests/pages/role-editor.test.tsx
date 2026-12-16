import { describe, expect, it } from "vitest";
import { render } from "@testing-library/react";
import { hasPermission } from "@/core/resources/resource-registry";
import { RESOURCE_BEHAVIORS } from "@/core/resources/overrides";
import {
  buildRoleTree,
  selectableNodeIds,
  type RoleNode,
} from "@/core/crud/role-tree";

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
    const rows: RoleNode[] = [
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
    const tree = buildRoleTree(rows, "zh-CN");
    expect(tree[0].key).toBe("orders");
    expect(tree[0].children?.[0].key).toBe("button:orders.create");
    // The rendered title badges the permission code (assert the element, not a
    // serialized string).
    const { container } = render(<>{tree[0].children?.[0].title}</>);
    expect(container.querySelector("code")?.textContent).toBe("orders.create");
  });

  it("localizes titles and orders siblings by sort then id", () => {
    const rows: RoleNode[] = [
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
    const tree = buildRoleTree(rows, "zh-CN");
    expect(tree).toHaveLength(1);
    expect(tree[0].title).toBe("系统");
    expect(tree[0].children?.map((child) => child.key)).toEqual(["a", "b"]);
  });

  it("never offers directories as bulk grants", () => {
    const rows: RoleNode[] = [
      { id: "system", parent_id: null, menu_type: "dir", title: "System", sort: 1 },
      { id: "system.users", parent_id: "system", menu_type: "menu", title: "Users", sort: 2 },
      {
        id: "button:system.user.create",
        parent_id: "system.users",
        menu_type: "button",
        title: "Create",
        permission: "system.user.create",
        sort: 3,
      },
    ];
    expect(selectableNodeIds(rows)).toEqual(["system.users", "button:system.user.create"]);
  });
});

describe("role write payload (v2)", () => {
  const toBody = RESOURCE_BEHAVIORS["system.roles"].toBody!;

  it("sends scope, status and sort instead of the removed permissions list", () => {
    const body = toBody(
      {
        id: "r1",
        name: "ops",
        remark: "",
        menu_ids: ["biz.orders", "button:orders.create"],
        data_scope: "dept",
        dept_ids: ["d1"],
        status: "disabled",
        sort: 7,
        permissions: ["orders.access"],
      },
      { mode: "edit" },
    );
    expect(body).toEqual({
      name: "ops",
      remark: null,
      status: "disabled",
      sort: 7,
      data_scope: "dept",
      menu_ids: ["biz.orders", "button:orders.create"],
    });
    // Server-owned: POST rejects a client id, PUT takes it from the path.
    expect(body).not.toHaveProperty("id");
    expect(body).not.toHaveProperty("permissions");
    // `dept_ids` only travels with a custom scope.
    expect(body).not.toHaveProperty("dept_ids");
  });

  it("carries the custom department set", () => {
    const body = toBody(
      { name: "ops", data_scope: "custom", dept_ids: ["d1", "d2"], menu_ids: [] },
      { mode: "create" },
    );
    expect(body).toMatchObject({ data_scope: "custom", dept_ids: ["d1", "d2"] });
  });

  it("defaults an untouched form to self/active/sort 0", () => {
    expect(toBody({ name: "ops" }, { mode: "create" })).toEqual({
      name: "ops",
      remark: null,
      status: "active",
      sort: 0,
      data_scope: "self",
      menu_ids: [],
    });
  });
});

describe("department write payload", () => {
  const toBody = RESOURCE_BEHAVIORS["system.depts"].toBody!;

  it("keeps status across an edit", () => {
    expect(
      toBody({ name: "HQ", parent_id: "", sort: 2, status: "disabled" }, { mode: "edit" }),
    ).toMatchObject({
      name: "HQ",
      parent_id: null,
      sort: 2,
      status: "disabled",
    });
  });
});

describe("protected user rows", () => {
  // Mirrors `modules/system/users/page.tsx::isProtectedUser`: the platform flag
  // is the only frozen-row rule (`builtin` roles no longer exist).
  const isProtected = (row: Record<string, unknown>) => Boolean(row.is_super_admin);

  it("protects only platform operators", () => {
    expect(isProtected({ id: "u1", username: "admin", is_super_admin: true })).toBe(true);
    expect(isProtected({ id: "u2", username: "alice", is_super_admin: false })).toBe(false);
    expect(isProtected({ id: "u3" })).toBe(false);
  });
});
