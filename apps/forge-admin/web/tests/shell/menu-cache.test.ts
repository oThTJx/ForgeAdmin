import { describe, expect, it } from "vitest";
import type { MenuNode } from "../../src/admin/shell/types";
import {
  clearCachedMenuTree,
  readCachedMenuTree,
  writeCachedMenuTree,
} from "../../src/shell/menu-cache";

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

const tree = [
  { id: "dashboard", title: "Dashboard", children: [] },
] as unknown as MenuNode[];

describe("menu-cache", () => {
  it("round-trips the menu tree per user", () => {
    const storage = memoryStorage();
    writeCachedMenuTree(storage, "user-a", tree);

    expect(readCachedMenuTree(storage, "user-a")).toEqual(tree);
    expect(readCachedMenuTree(storage, "user-b")).toBeNull();
  });

  it("ignores corrupt or non-array payloads", () => {
    const storage = memoryStorage();
    storage.setItem("forge_menu_tree:user-a", "{not-json");
    expect(readCachedMenuTree(storage, "user-a")).toBeNull();

    storage.setItem("forge_menu_tree:user-a", JSON.stringify({ id: "x" }));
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
