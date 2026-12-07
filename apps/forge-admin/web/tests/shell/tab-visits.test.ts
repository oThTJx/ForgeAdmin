import { describe, expect, it } from "vitest";
import { addVisit, isPaneMounted, pruneVisits } from "../../src/shell/tab-visits";

describe("tab-visits", () => {
  it("mounts the active tab even before it has been visited", () => {
    const visited = new Set<string>();
    expect(isPaneMounted(visited, "/orders", "/orders")).toBe(true);
    expect(isPaneMounted(visited, "/orders", "/dashboard")).toBe(false);
  });

  it("keeps a tab mounted after it loses focus", () => {
    const visited = addVisit(new Set(), "/orders");
    expect(isPaneMounted(visited, "/orders", "/dashboard")).toBe(true);
  });

  it("returns the same set when the visit already exists", () => {
    const visited = addVisit(new Set(), "/orders");
    expect(addVisit(visited, "/orders")).toBe(visited);
  });

  it("prunes visits for tabs that no longer exist", () => {
    const visited = pruneVisits(new Set(["/orders", "/closed"]), [
      "/dashboard",
      "/orders",
    ]);
    expect([...visited]).toEqual(["/orders"]);
  });

  it("returns the same set when every visited tab is still open", () => {
    const visited = new Set(["/orders"]);
    expect(pruneVisits(visited, ["/orders", "/dashboard"])).toBe(visited);
  });
});
