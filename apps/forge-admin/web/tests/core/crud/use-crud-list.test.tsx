import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { type ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { useCrudList } from "@/core/crud/use-crud-list";
import type { CrudResource } from "@/core/resources/resource-registry";
import { ADMIN_QUERY_CLIENT_CONFIG } from "@/runtime/query-client";

const resource: CrudResource = {
  key: "orders",
  schemaId: "orders",
  titleKey: "orders.title",
  listPath: "/admin/orders",
  writePath: "/admin/orders",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: {
    create: true,
    edit: true,
    delete: true,
    softDelete: false,
    excel: false,
    batchDelete: false,
  },
  columns: [],
  relations: [],
};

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
    wrapper({ children }: { children: ReactNode }) {
      return (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      );
    },
  };
}

describe("useCrudList (resource-scoped)", () => {
  it("loads rows for the current page and refetches on setPage", async () => {
    const { wrapper } = harness();
    const load = vi.fn(async (input: { page: number }) => ({
      rows: [{ id: String(input.page) }],
      total: 40,
    }));

    const { result } = renderHook(
      () =>
        useCrudList<{ id: string }>(
          resource,
          { page: 1, pageSize: 20, tree: false },
          load,
        ),
      { wrapper },
    );

    await waitFor(() => expect(result.current.rows[0]?.id).toBe("1"));
    expect(result.current.total).toBe(40);
    expect(result.current.page).toBe(1);

    act(() => {
      result.current.setPage(2);
    });
    await waitFor(() => expect(result.current.rows[0]?.id).toBe("2"));
    expect(result.current.page).toBe(2);
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("resets to page 1 when filters change", async () => {
    const { wrapper } = harness();
    const load = vi.fn(async (input: { page: number; filters?: Record<string, unknown> }) => ({
      rows: [{ id: `${input.page}-${input.filters?.status ?? ""}` }],
      total: 1,
    }));

    const { result } = renderHook(
      () =>
        useCrudList<{ id: string }>(
          resource,
          { page: 3, pageSize: 20, tree: false },
          load,
        ),
      { wrapper },
    );

    await waitFor(() => expect(result.current.page).toBe(3));

    act(() => {
      result.current.setFilters({ status: "open" });
    });

    await waitFor(() => {
      expect(result.current.page).toBe(1);
      expect(result.current.filters.status).toBe("open");
      expect(result.current.rows[0]?.id).toBe("1-open");
    });
  });

  it("tracks selection independently of the query", async () => {
    const { wrapper } = harness();
    const load = vi.fn(async () => ({ rows: [{ id: "a" }, { id: "b" }], total: 2 }));

    const { result } = renderHook(
      () =>
        useCrudList<{ id: string }>(
          resource,
          { page: 1, pageSize: 20, tree: false },
          load,
        ),
      { wrapper },
    );

    await waitFor(() => expect(result.current.rows).toHaveLength(2));

    act(() => {
      result.current.setSelection(["a"]);
    });
    expect(result.current.selection).toEqual(["a"]);
  });

  it("keeps pagination independent of applyQuery filter commits", async () => {
    const { wrapper } = harness();
    const load = vi.fn(async (input: { page: number; filters?: Record<string, unknown> }) => ({
      rows: [{ id: `${input.page}-${input.filters?.status ?? ""}` }],
      total: 40,
    }));

    const { result } = renderHook(
      () =>
        useCrudList<{ id: string }>(
          resource,
          { page: 1, pageSize: 20, tree: false },
          load,
        ),
      { wrapper },
    );

    await waitFor(() => expect(result.current.rows[0]?.id).toBe("1-"));

    act(() => {
      result.current.setPage(2);
    });
    await waitFor(() => expect(result.current.page).toBe(2));
    const pageCalls = load.mock.calls.length;

    act(() => {
      result.current.setPage(2);
    });
    expect(result.current.page).toBe(2);
    expect(load.mock.calls.length).toBe(pageCalls);

    act(() => {
      result.current.applyQuery({ filters: { status: "open" } });
    });
    await waitFor(() => {
      expect(result.current.page).toBe(1);
      expect(result.current.filters.status).toBe("open");
      expect(result.current.rows[0]?.id).toBe("1-open");
    });
  });

  it("keeps the previous page visible while the next page loads", async () => {
    const { wrapper } = harness();
    let finishSecond!: (value: {
      rows: Array<{ id: string }>;
      total: number;
    }) => void;
    const load = vi
      .fn()
      .mockResolvedValueOnce({ rows: [{ id: "1" }], total: 2 })
      .mockReturnValueOnce(
        new Promise((resolve) => {
          finishSecond = resolve;
        }),
      );

    const { result } = renderHook(
      () =>
        useCrudList<{ id: string }>(
          resource,
          { page: 1, pageSize: 20, tree: false },
          load,
        ),
      { wrapper },
    );

    await waitFor(() => expect(result.current.rows[0]?.id).toBe("1"));

    act(() => {
      result.current.setPage(2);
    });
    await waitFor(() => expect(result.current.loading).toBe(true));
    expect(result.current.rows[0]?.id).toBe("1");

    finishSecond({ rows: [{ id: "2" }], total: 2 });
    await waitFor(() => expect(result.current.rows[0]?.id).toBe("2"));
  });
});
