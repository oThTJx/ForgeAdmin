import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { Activity, type ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { ADMIN_QUERY_CLIENT_CONFIG } from "../../src/shell/query-client";
import { useCrudList } from "../../src/pages/crud/use-crud-list";

function harness() {
  const client = new QueryClient({
    defaultOptions: {
      ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions,
      queries: {
        ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions?.queries,
        retry: false,
      },
    },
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

  it("does not refetch when a hidden Activity becomes visible again", async () => {
    const { client } = harness();
    const load = vi.fn(
      async ({ page }: { page: number }) => ({
        rows: [{ id: page }],
        total: 1,
      }),
    );

    function ListProbe() {
      const list = useCrudList<{ id: number }>({
        resourceId: "orders",
        input: { page: 1, pageSize: 20, tree: false },
        load,
      });
      return <span>{list.rows[0]?.id ?? 0}</span>;
    }

    const tree = (mode: "visible" | "hidden") => (
      <QueryClientProvider client={client}>
        <Activity mode={mode}>
          <ListProbe />
        </Activity>
      </QueryClientProvider>
    );

    const view = render(tree("visible"));
    await waitFor(() => expect(screen.getByText("1")).toBeTruthy());

    await act(async () => {
      view.rerender(tree("hidden"));
    });
    await act(async () => {
      view.rerender(tree("visible"));
      await new Promise((resolve) => setTimeout(resolve, 25));
    });

    expect(load).toHaveBeenCalledTimes(1);
  });
});
