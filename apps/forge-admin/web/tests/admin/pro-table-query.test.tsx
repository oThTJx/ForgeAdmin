import {
  QueryClient,
  QueryClientProvider,
} from "@tanstack/react-query";
import { act, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { useProTableCache } from "../../src/admin/query/pro-table";

type Params = { current?: number; pageSize?: number; q?: string };
type Input = { start: number; limit: number; q?: string };
type Row = { id: number };

function harness() {
  const client = new QueryClient();
  return {
    client,
    wrapper({ children }: { children: ReactNode }) {
      return (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      );
    },
  };
}

describe("useProTableCache", () => {
  it("reuses cached pages and bypasses them after explicit reload", async () => {
    const { wrapper } = harness();
    const load = vi.fn(async (input: Input) => ({
      data: [{ id: input.start }] as Row[],
      total: 2,
    }));
    const { result } = renderHook(
      () =>
        useProTableCache<Params, Input, Row>({
          keyPrefix: ["admin", "test", "list"],
          selectInput: (params) => ({
            start: ((params.current ?? 1) - 1) * (params.pageSize ?? 20),
            limit: params.pageSize ?? 20,
            q: params.q,
          }),
          load,
        }),
      { wrapper },
    );

    expect(result.current.hasCached({ current: 1, pageSize: 20 })).toBe(false);
    await act(async () => {
      await result.current.request({ current: 1, pageSize: 20 });
    });
    expect(result.current.hasCached({ current: 1, pageSize: 20 })).toBe(true);
    await act(async () => {
      await result.current.request({ current: 1, pageSize: 20 });
    });
    expect(load).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.request({ current: 2, pageSize: 20 });
    });
    expect(load).toHaveBeenCalledTimes(2);

    act(() => result.current.clearForReload());
    expect(result.current.hasCached({ current: 2, pageSize: 20 })).toBe(false);
    await act(async () => {
      await result.current.request({ current: 2, pageSize: 20 });
    });
    expect(load).toHaveBeenCalledTimes(3);
  });
});
