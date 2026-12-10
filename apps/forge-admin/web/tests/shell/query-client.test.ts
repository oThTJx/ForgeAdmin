import { describe, expect, it } from "vitest";
import { ADMIN_QUERY_CLIENT_CONFIG } from "@/runtime/query-client";

describe("ADMIN_QUERY_CLIENT_CONFIG", () => {
  it("does not refetch every keep-alive tab on focus, reconnect, or remount", () => {
    const queries = ADMIN_QUERY_CLIENT_CONFIG.defaultOptions?.queries;
    expect(queries?.refetchOnMount).toBe(false);
    expect(queries?.refetchOnWindowFocus).toBe(false);
    expect(queries?.refetchOnReconnect).toBe(false);
  });
});
