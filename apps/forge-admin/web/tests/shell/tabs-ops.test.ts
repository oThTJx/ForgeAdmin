import { describe, expect, it } from "vitest";
import {
  closeTabsLeft,
  closeTabsRight,
  withActiveTab,
  reorderTabList,
  retainAllowedTabs,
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

  it("makes a newly active route available in the rendered tab list immediately", () => {
    const active = { path: "/monitor/sessions", closable: true };

    expect(withActiveTab(tabs.slice(0, 1), active, tabs[0]!).map((tab) => tab.path)).toEqual([
      "/dashboard",
      "/monitor/sessions",
    ]);
  });

  it("keeps the existing tab list when the active route is already present", () => {
    expect(withActiveTab(tabs, tabs[1]!, tabs[0]!)).toBe(tabs);
  });

  it("drops every tab that is no longer allowed including fixed affix tabs", () => {
    expect(retainAllowedTabs(tabs, ["/orders"]).map((tab) => tab.path)).toEqual([
      "/orders",
    ]);
    expect(
      retainAllowedTabs(
        [
          { path: "/dashboard", closable: false },
          { path: "/fixed", closable: false },
        ],
        ["/dashboard"],
      ).map((tab) => tab.path),
    ).toEqual(["/dashboard"]);
  });
});
