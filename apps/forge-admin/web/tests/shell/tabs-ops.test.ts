import { describe, expect, it } from "vitest";
import {
  closeTabsLeft,
  closeTabsRight,
  reorderTabList,
  tabPathAfterClose,
} from "../../src/shell/tabs-ops";

const tabs = [
  { path: "/dashboard", closable: false },
  { path: "/system/users", closable: true },
  { path: "/system/roles", closable: true },
  { path: "/orders", closable: true },
];

describe("tabs-ops", () => {
  it("closeLeft keeps affix and target onward", () => {
    expect(closeTabsLeft(tabs, "/system/roles").map((t) => t.path)).toEqual([
      "/dashboard",
      "/system/roles",
      "/orders",
    ]);
  });

  it("closeRight drops only closable tabs to the right", () => {
    expect(closeTabsRight(tabs, "/system/users").map((t) => t.path)).toEqual([
      "/dashboard",
      "/system/users",
    ]);
  });

  it("reorder refuses to move affix and never inserts before affix", () => {
    expect(reorderTabList(tabs, "/dashboard", "/orders")).toEqual(tabs);
    expect(reorderTabList(tabs, "/orders", "/dashboard").map((t) => t.path)).toEqual([
      "/dashboard",
      "/orders",
      "/system/users",
      "/system/roles",
    ]);
  });

  it("activates the right neighbor, then falls back left", () => {
    expect(tabPathAfterClose(tabs.slice(0, 1).concat(tabs.slice(2)), 1)).toBe(
      "/system/roles",
    );
    expect(tabPathAfterClose(tabs.slice(0, 2), 2)).toBe("/system/users");
    expect(tabPathAfterClose([], 4)).toBeUndefined();
  });
});
