import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { ADMIN_QUERY_CLIENT_CONFIG } from "../../src/shell/query-client";
import { useAsyncResource } from "../../src/shell/use-async-resource";

function wrapper(client: QueryClient) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
  };
}

describe("useAsyncResource with TanStack Query", () => {
  it("hydrates a remount from the query cache without an implicit refresh", async () => {
    const client = new QueryClient({
      defaultOptions: {
        ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions,
        queries: {
          ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions?.queries,
          retry: false,
        },
      },
    });
    const firstLoad = vi.fn().mockResolvedValue({ value: 1 });
    const first = renderHook(
      () => useAsyncResource(["demo"], firstLoad, { value: 0 }),
      { wrapper: wrapper(client) },
    );
    await waitFor(() => expect(first.result.current.data.value).toBe(1));
    first.unmount();

    const secondLoad = vi.fn(() => new Promise<{ value: number }>(() => {}));
    const second = renderHook(
      () => useAsyncResource(["demo"], secondLoad, { value: 0 }),
      { wrapper: wrapper(client) },
    );

    expect(second.result.current.data.value).toBe(1);
    expect(second.result.current.initialLoading).toBe(false);
    expect(secondLoad).not.toHaveBeenCalled();
  });
});
