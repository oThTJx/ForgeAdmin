import { describe, expect, it } from "vitest";
import { ADMIN_QUERY_CLIENT_CONFIG } from "@/runtime/query-client";

describe("ADMIN_QUERY_CLIENT_CONFIG", () => {
  it("does not refetch every keep-alive tab on focus, reconnect, or remount", () => {
    const queries = ADMIN_QUERY_CLIENT_CONFIG.defaultOptions?.queries;
    expect(queries?.refetchOnMount).toBe(false);
    expect(queries?.refetchOnWindowFocus).toBe(false);
    expect(queries?.refetchOnReconnect).toBe(false);
  });

  it("keeps a finite gcTime so inactive query data can expire", () => {
    const gcTime = ADMIN_QUERY_CLIENT_CONFIG.defaultOptions?.queries?.gcTime;
    expect(typeof gcTime).toBe("number");
    expect(gcTime).toBeGreaterThan(0);
    expect(Number.isFinite(gcTime as number)).toBe(true);
  });
});
