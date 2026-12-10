import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { createAdminApiClient } from "@/core/http/client";
import { createSessionLoss } from "@/runtime/auth/session-loss";

describe("session loss (401 handler)", () => {
  it("fires navigate once for a burst of 401s (client latch)", async () => {
    const navigate = vi.fn();
    const clearSessionHint = vi.fn();
    const clearQueryCache = vi.fn();
    const invalidateMe = vi.fn();
    const queryClient = new QueryClient();
    queryClient.setQueryData(["identity"], { id: "u1" });
    queryClient.setQueryData(["page"], { rows: [1] });

    const client = createAdminApiClient({
      fetchImpl: async () =>
        new Response(JSON.stringify({ error: "unauthorized" }), { status: 401 }),
    });

    client.setUnauthorizedHandler(
      createSessionLoss({
        client,
        queryClient,
        navigate,
        clearSessionHint,
        clearQueryCache,
        invalidateMe,
      }),
    );

    await expect(client.get("/a")).rejects.toBeTruthy();
    await expect(client.get("/b")).rejects.toBeTruthy();
    await expect(client.get("/c")).rejects.toBeTruthy();

    expect(navigate).toHaveBeenCalledTimes(1);
    expect(navigate).toHaveBeenCalledWith("/login", { replace: true });
    expect(clearSessionHint).toHaveBeenCalledTimes(1);
    expect(clearQueryCache).toHaveBeenCalledTimes(1);
    expect(invalidateMe).toHaveBeenCalledTimes(1);
    expect(queryClient.getQueryCache().getAll()).toHaveLength(0);
  });
});
