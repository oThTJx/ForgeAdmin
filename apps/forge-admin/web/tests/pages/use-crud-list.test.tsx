/**
 * Compatibility suite: the resource-scoped hook lives under tests/core/crud.
 * Keep a thin Activity regression here since CRUD pages mount under keep-alive.
 */
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import { Activity } from "react";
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

describe("useCrudList Activity resume", () => {
  it("does not refetch when a hidden Activity becomes visible again", async () => {
    const client = new QueryClient({
      defaultOptions: {
        ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions,
        queries: {
          ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions?.queries,
          retry: false,
        },
      },
    });
    const load = vi.fn(async ({ page }: { page: number }) => ({
      rows: [{ id: String(page) }],
      total: 1,
    }));

    function ListProbe() {
      const list = useCrudList(resource, { page: 1, pageSize: 20, tree: false }, load);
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
