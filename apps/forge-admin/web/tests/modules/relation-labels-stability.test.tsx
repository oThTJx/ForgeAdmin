import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CrudResource } from "@/core/resources/resource-registry";
import { useRelationLabels } from "@/core/crud/use-relation-labels";

vi.mock("@/core/crud/fields/async-select", () => ({
  loadRelationOptions: vi.fn(async () => [
    { value: "a", label: "Alpha" },
    { value: "b", label: "Beta" },
  ]),
}));

function makeResource(asyncSelectCount: number): CrudResource {
  return {
    schemaId: "task.schedules",
    listPath: "/admin/schedules",
    writePath: "/admin/schedules",
    idField: "id",
    columns: Array.from({ length: asyncSelectCount }, (_, index) => ({
      key: `rel${index}`,
      title: `Rel ${index}`,
      editor: {
        type: "asyncSelect",
        endpoint: `/admin/rel-${index}`,
        labelField: "name",
        valueField: "id",
      },
    })),
    capabilities: {},
  } as unknown as CrudResource;
}

describe("useRelationLabels stability", () => {
  afterEach(cleanup);

  it("keeps the same maps across parent re-renders when query data is unchanged", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    const resource = makeResource(3);
    const rows = [{ rel0: "a", rel1: "b", rel2: "a" }];

    const { result, rerender } = renderHook(
      () => useRelationLabels(resource, rows),
      { wrapper },
    );

    // Wait for queries to settle.
    await vi.waitFor(() => {
      expect(result.current.rel0?.size).toBe(2);
    });

    const first = result.current;
    rerender();
    rerender();
    expect(result.current).toBe(first);
    expect(result.current.rel0).toBe(first.rel0);
    expect(result.current.rel1).toBe(first.rel1);
    expect(result.current.rel2).toBe(first.rel2);
  });
});
