import { describe, expect, it } from "vitest";
import type { MenuNode } from "@/core/menu/model";
import {
  clearCachedMenuTree,
  readCachedMenuTree,
  writeCachedMenuTree,
} from "@/runtime/menu-cache";

type WebStorage = {
  getItem: (key: string) => string | null;
  setItem: (key: string, value: string) => void;
  removeItem: (key: string) => void;
};

function memoryStorage(): WebStorage {
  const map = new Map<string, string>();
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
    removeItem: (key) => {
      map.delete(key);
    },
  };
}

const tree: MenuNode[] = [
  {
    id: "dashboard",
    title: "Dashboard",
    menu_type: "menu",
    sort: 0,
    path: "/dashboard",
    component_key: "dashboard",
    enabled: true,
    visible: true,
    keep_alive: true,
    iframe: false,
    fixed_tab: false,
    hide_tab: false,
    always_show: true,
    badge_dot: false,
    children: [],
  },
];

describe("menu-cache", () => {
  it("ignores the unversioned old cache without treating it as data", () => {
    const storage = memoryStorage();
    const oldValue = JSON.stringify([{ id: "old" }]);
    storage.setItem("forge_menu_tree:user-a", oldValue);
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
    expect(storage.getItem("forge_menu_tree:user-a")).toBe(oldValue);
  });

  it("never reads v5 entries, even when they hold a valid tree", () => {
    const storage = memoryStorage();
    const v5Value = JSON.stringify(tree);
    storage.setItem("forge_menu_tree:v5:user-a:none", v5Value);
    storage.setItem("forge_menu_tree:v5:user-a:none:commerce.suite", v5Value);

    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
    expect(readCachedMenuTree(storage, "user-a", undefined, "commerce.suite")).toBeNull();
    // Old key prefixes are ignored; only the current cache prefix is read.
    expect(storage.getItem("forge_menu_tree:v5:user-a:none")).toBe(v5Value);
  });

  it("round-trips only forge_menu_tree:v6 keyed by user+tenant+product", () => {
    const storage = memoryStorage();
    writeCachedMenuTree(storage, "user-a", tree);
    expect(storage.getItem("forge_menu_tree:v6:user-a:none:none")).not.toBeNull();
    expect(readCachedMenuTree(storage, "user-a")).toEqual(tree);
    expect(readCachedMenuTree(storage, "user-b")).toBeNull();

    writeCachedMenuTree(storage, "user-a", tree, "t1", "commerce.suite");
    expect(storage.getItem("forge_menu_tree:v6:user-a:t1:commerce.suite")).not.toBeNull();
    expect(readCachedMenuTree(storage, "user-a", "t1", "commerce.suite")).toEqual(tree);
    expect(readCachedMenuTree(storage, "user-a", "t1", "content.suite")).toBeNull();
    expect(readCachedMenuTree(storage, "user-a", "t2", "commerce.suite")).toBeNull();
  });

  it("isolates tenants that share one user and product", () => {
    const storage = memoryStorage();
    const other: MenuNode[] = [{ ...tree[0]!, id: "tenant-b-home", path: "/t2/home" }];

    writeCachedMenuTree(storage, "user-a", tree, "t1", "commerce.suite");
    writeCachedMenuTree(storage, "user-a", other, "t2", "commerce.suite");

    expect(readCachedMenuTree(storage, "user-a", "t1", "commerce.suite")).toEqual(tree);
    expect(readCachedMenuTree(storage, "user-a", "t2", "commerce.suite")).toEqual(other);
    expect(readCachedMenuTree(storage, "user-a", "t3", "commerce.suite")).toBeNull();
  });

  it("ignores corrupt or non-array payloads", () => {
    const storage = memoryStorage();
    storage.setItem("forge_menu_tree:v6:user-a:none:none", "{not-json");
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();

    storage.setItem("forge_menu_tree:v6:user-a:none:none", JSON.stringify({ id: "x" }));
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
  });

  it("drops incomplete node shapes", () => {
    const storage = memoryStorage();
    storage.setItem(
      "forge_menu_tree:v6:user-a:none:none",
      JSON.stringify([{ id: "dashboard", title: "Dashboard" }]),
    );
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();

    storage.setItem(
      "forge_menu_tree:v6:user-a:none:none",
      JSON.stringify([
        {
          id: "dashboard",
          title: "Dashboard",
          menu_type: "menu",
          sort: 0,
        },
      ]),
    );
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
    expect(storage.getItem("forge_menu_tree:v6:user-a:none:none")).toBeNull();

    storage.setItem(
      "forge_menu_tree:v6:user-a:none:none",
      JSON.stringify([
        {
          ...tree[0],
          menu_type: "button",
        },
      ]),
    );
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
  });

  it("drops only the requested scope when asked", () => {
    const storage = memoryStorage();
    writeCachedMenuTree(storage, "user-a", tree, "t1", "commerce.suite");
    writeCachedMenuTree(storage, "user-a", tree, "t2", "commerce.suite");
    clearCachedMenuTree(storage, "user-a", "t1", "commerce.suite");
    expect(readCachedMenuTree(storage, "user-a", "t1", "commerce.suite")).toBeNull();
    expect(readCachedMenuTree(storage, "user-a", "t2", "commerce.suite")).toEqual(tree);
  });

  it("never throws when storage rejects the write", () => {
    const storage: WebStorage = {
      getItem: () => null,
      setItem: () => {
        throw new Error("quota exceeded");
      },
      removeItem: () => undefined,
    };

    expect(() => writeCachedMenuTree(storage, "user-a", tree)).not.toThrow();
  });
});
