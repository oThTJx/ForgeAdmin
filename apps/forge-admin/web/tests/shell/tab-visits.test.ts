import { describe, expect, it } from "vitest";
import {
  addVisit,
  evictLeastRecentTabs,
  isPaneMounted,
  MAX_OPEN_TABS,
  mostRecent,
  pruneVisits,
} from "@/runtime/tab-visits";

describe("tab-visits", () => {
  it("mounts the active tab even before it has been visited", () => {
    const visited: string[] = [];
    expect(isPaneMounted(visited, "/orders", "/orders")).toBe(true);
    expect(isPaneMounted(visited, "/orders", "/dashboard")).toBe(false);
  });

  it("keeps a tab mounted after it loses focus", () => {
    const visited = addVisit([], "/orders");
    expect(isPaneMounted(visited, "/orders", "/dashboard")).toBe(true);
  });

  it("returns the same list when the path is already most recent", () => {
    const visited = addVisit([], "/orders");
    expect(addVisit(visited, "/orders")).toBe(visited);
  });

  it("moves a revisit to the most-recent end", () => {
    const visited = addVisit(addVisit([], "/orders"), "/users");
    expect([...addVisit(visited, "/orders")]).toEqual(["/users", "/orders"]);
  });

  it("prunes visits for tabs that no longer exist", () => {
    const visited = pruneVisits(["/orders", "/closed"], [
      "/dashboard",
      "/orders",
    ]);
    expect([...visited]).toEqual(["/orders"]);
  });

  it("returns the same list when every visited tab is still open", () => {
    const visited = ["/orders"] as const;
    expect(pruneVisits(visited, ["/orders", "/dashboard"])).toBe(visited);
  });

  it("returns the k most recent paths including active", () => {
    const visited = ["/a", "/b", "/c", "/d"];
    expect([...mostRecent(visited, "/c", 2)].sort()).toEqual(["/c", "/d"].sort());
    expect([...mostRecent(visited, "/e", 2)].sort()).toEqual(["/d", "/e"].sort());
  });

  it("evicts the least recently activated closable tabs over the cap", () => {
    const tabs = [
      { path: "/home", closable: false },
      ...Array.from({ length: 14 }, (_, i) => ({
        path: `/p${i}`,
        closable: true,
      })),
    ];
    // Activation order: p0 oldest … p13 newest; active is p13.
    const visitOrder = tabs.filter((t) => t.closable).map((t) => t.path);
    const next = evictLeastRecentTabs(tabs, visitOrder, "/p13", MAX_OPEN_TABS);
    expect(next.length).toBeLessThanOrEqual(MAX_OPEN_TABS);
    expect(next.some((t) => t.path === "/home")).toBe(true);
    expect(next.some((t) => t.path === "/p13")).toBe(true);
    expect(next.some((t) => t.path === "/p0")).toBe(false);
    expect(next.some((t) => t.path === "/p1")).toBe(false);
  });
});
