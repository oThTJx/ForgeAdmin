import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { useCrudList } from "../../src/pages/crud/use-crud-list";

function harness() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return {
    client,
    wrapper({ children }: { children: ReactNode }) {
      return (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      );
    },
  };
}

describe("useCrudList", () => {
  it("uses the resource input as the query identity", async () => {
    const { wrapper } = harness();
    const load = vi.fn(async ({ page }: { page: number }) => ({
      rows: [{ id: page }],
      total: 2,
    }));
    const { result, rerender } = renderHook(
      ({ page }: { page: number }) =>
        useCrudList<{ id: number }>({
          resourceId: "orders",
          input: { page, pageSize: 20, tree: false },
          load,
        }),
      { initialProps: { page: 1 }, wrapper },
    );

    await waitFor(() => expect(result.current.rows[0]?.id).toBe(1));
    rerender({ page: 2 });
    await waitFor(() => expect(result.current.rows[0]?.id).toBe(2));
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("keeps the previous page visible while the next page loads", async () => {
    const { wrapper } = harness();
    let finishSecond!: (value: {
      rows: Array<{ id: number }>;
      total: number;
    }) => void;
    const load = vi
      .fn()
      .mockResolvedValueOnce({ rows: [{ id: 1 }], total: 2 })
      .mockReturnValueOnce(
        new Promise((resolve) => {
          finishSecond = resolve;
        }),
      );
    const { result, rerender } = renderHook(
      ({ page }: { page: number }) =>
        useCrudList<{ id: number }>({
          resourceId: "orders",
          input: { page, pageSize: 20, tree: false },
          load,
        }),
      { initialProps: { page: 1 }, wrapper },
    );

    await waitFor(() => expect(result.current.rows[0]?.id).toBe(1));
    rerender({ page: 2 });
    await waitFor(() => expect(result.current.fetching).toBe(true));
    expect(result.current.rows[0]?.id).toBe(1);

    finishSecond({ rows: [{ id: 2 }], total: 2 });
    await waitFor(() => expect(result.current.rows[0]?.id).toBe(2));
  });
});
