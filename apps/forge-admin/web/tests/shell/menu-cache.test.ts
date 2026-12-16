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

  it("round-trips only forge_menu_tree:v5 keyed by user+product", () => {
    const storage = memoryStorage();
    writeCachedMenuTree(storage, "user-a", tree);
    expect(storage.getItem("forge_menu_tree:v5:user-a:none")).not.toBeNull();
    expect(readCachedMenuTree(storage, "user-a")).toEqual(tree);
    expect(readCachedMenuTree(storage, "user-b")).toBeNull();

    writeCachedMenuTree(storage, "user-a", tree, "commerce.suite");
    expect(storage.getItem("forge_menu_tree:v5:user-a:commerce.suite")).not.toBeNull();
    expect(readCachedMenuTree(storage, "user-a", "commerce.suite")).toEqual(tree);
    expect(readCachedMenuTree(storage, "user-a", "content.suite")).toBeNull();
  });

  it("ignores corrupt or non-array payloads", () => {
    const storage = memoryStorage();
    storage.setItem("forge_menu_tree:v5:user-a:none", "{not-json");
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();

    storage.setItem("forge_menu_tree:v5:user-a:none", JSON.stringify({ id: "x" }));
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
  });

  it("drops incomplete node shapes", () => {
    const storage = memoryStorage();
    storage.setItem(
      "forge_menu_tree:v5:user-a:none",
      JSON.stringify([{ id: "dashboard", title: "Dashboard" }]),
    );
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();

    storage.setItem(
      "forge_menu_tree:v5:user-a:none",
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
    expect(storage.getItem("forge_menu_tree:v5:user-a:none")).toBeNull();

    storage.setItem(
      "forge_menu_tree:v5:user-a:none",
      JSON.stringify([
        {
          ...tree[0],
          menu_type: "button",
        },
      ]),
    );
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
  });

  it("drops the cache when asked", () => {
    const storage = memoryStorage();
    writeCachedMenuTree(storage, "user-a", tree);
    clearCachedMenuTree(storage, "user-a");
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();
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
