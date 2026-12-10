import { describe, expect, it } from "vitest";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";

describe("admin query foundation", () => {
  it("keeps query keys stable by value and distinct by response input", () => {
    expect(adminQueryKeys.kb.search("pricing", "operator")).not.toEqual(
      adminQueryKeys.kb.search("pricing", "customer"),
    );
    expect(adminQueryKeys.kb.search("pricing", "operator")).toEqual(
      adminQueryKeys.kb.search("pricing", "operator"),
    );
    expect(adminQueryKeys.permissions.codes()[0]).toBe("admin");
  });

  it("defines shared freshness and remount policies", () => {
    expect(queryPolicy.reference).toEqual({
      staleTime: 300_000,
      gcTime: 10 * 60_000,
      refetchOnMount: false,
    });
    expect(queryPolicy.page).toEqual({
      staleTime: 30_000,
      gcTime: 10 * 60_000,
      refetchOnMount: false,
    });
    expect(queryPolicy.live).toEqual({
      gcTime: 10 * 60_000,
      refetchOnMount: false,
    });
  });

  it("bounds garbage collection so paging cannot grow the cache forever", () => {
    // These were `Infinity` until bounded cache growth landed: an unbounded
    // gcTime keeps every visited page's rows alive for the whole session.
    for (const policy of Object.values(queryPolicy)) {
      expect(Number.isFinite(policy.gcTime)).toBe(true);
      expect(policy.gcTime).toBeGreaterThan(0);
    }
  });
});