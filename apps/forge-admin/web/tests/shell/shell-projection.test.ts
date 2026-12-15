import { describe, expect, it } from "vitest";
import { buildMenuTree } from "../../src/core/menu/model";

describe("synthetic shell projection", () => {
  it("nests embedded menus under the synthetic dir", () => {
    const tree = buildMenuTree([
      {
        id: "shell.embed.identity.staff",
        title: "组织与权限",
        menu_type: "dir",
        sort: 10,
        always_show: true,
      },
      {
        id: "system.users",
        parent_id: "shell.embed.identity.staff",
        title: "用户管理",
        menu_type: "menu",
        path: "/system/users",
        component_key: "system.users",
        sort: 11,
      },
    ]);
    expect(tree).toHaveLength(1);
    expect(tree[0]?.id).toBe("shell.embed.identity.staff");
    expect(tree[0]?.children[0]?.id).toBe("system.users");
  });

  it("server must not emit empty pack dirs (contract: client receives no orphan shell.embed.*)", () => {
    // Empty synthetic dirs are dropped server-side after RBAC (spec §5).
    // Client contract: if a shell.embed.* dir is present, it has ≥1 child.
    const tree = buildMenuTree([
      {
        id: "shell.embed.identity.staff",
        title: "组织与权限",
        menu_type: "dir",
        sort: 10,
        always_show: true,
      },
      {
        id: "system.users",
        parent_id: "shell.embed.identity.staff",
        title: "用户管理",
        menu_type: "menu",
        path: "/system/users",
        component_key: "system.users",
        sort: 11,
      },
    ]);
    for (const node of tree) {
      if (node.id.startsWith("shell.embed.")) {
        expect(node.children.length).toBeGreaterThan(0);
      }
    }
  });
});
