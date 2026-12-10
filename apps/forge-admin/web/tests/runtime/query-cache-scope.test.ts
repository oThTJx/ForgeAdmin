import { QueryClient } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  invalidateTabQueries,
  registerQueryClient,
  unregisterQueryClient,
} from "@/runtime/query-cache";

describe("invalidateTabQueries", () => {
  afterEach(() => {
    // Ensure no leftover client registration.
    unregisterQueryClient(new QueryClient());
  });

  it("invalidates only active observers", () => {
    const client = new QueryClient();
    registerQueryClient(client);
    const spy = vi.spyOn(client, "invalidateQueries");

    invalidateTabQueries("/system/users");

    expect(spy).toHaveBeenCalledWith({ type: "active" });
    spy.mockRestore();
    unregisterQueryClient(client);
  });
});
