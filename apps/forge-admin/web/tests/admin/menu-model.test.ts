import { describe, expect, it } from "vitest";
import { buildMenuTree, menuDefaults } from "@/admin/menu/model";

describe("menu model", () => {
  it("builds a sorted forest from flat rows", () => {
    const tree = buildMenuTree([
      menuDefaults({
        id: "child",
        parent_id: "root",
        title: "Child",
        menu_type: "menu",
        path: "/child",
        component_key: "child",
        sort: 2,
      }),
      menuDefaults({
        id: "root",
        title: "Root",
        menu_type: "dir",
        sort: 1,
      }),
      menuDefaults({
        id: "sibling",
        parent_id: "root",
        title: "Sibling",
        menu_type: "menu",
        path: "/sibling",
        component_key: "sibling",
        sort: 1,
      }),
    ]);
    expect(tree).toHaveLength(1);
    expect(tree[0]!.id).toBe("root");
    expect(tree[0]!.children.map((c) => c.id)).toEqual(["sibling", "child"]);
  });
});
