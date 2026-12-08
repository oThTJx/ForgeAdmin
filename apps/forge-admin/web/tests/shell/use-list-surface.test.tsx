import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it } from "vitest";
import { useListSurface } from "../../src/shell/use-list-surface";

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

describe("useListSurface", () => {
  it("seeds from its snapshot and stays ready without pending", () => {
    const { wrapper } = harness();
    const { result, unmount } = renderHook(
      () =>
        useListSurface<{ id: number }>({
          seed: { rows: [{ id: 1 }], total: 1 },
        }),
      { wrapper },
    );
    expect(result.current.ready).toBe(true);
    expect(result.current.pending).toBe(false);
    expect(result.current.rows).toEqual([{ id: 1 }]);
    unmount();
  });

  it("ignores superseded commits", () => {
    const { wrapper } = harness();
    const { result } = renderHook(
      () => useListSurface<{ id: number }>(),
      { wrapper },
    );
    let first = 0;
    let second = 0;
    act(() => {
      first = result.current.begin();
      second = result.current.begin();
    });
    act(() => {
      result.current.commit(first, { rows: [{ id: 1 }], total: 1 });
    });
    expect(result.current.rows).toEqual([]);
    act(() => {
      result.current.commit(second, { rows: [{ id: 2 }], total: 1 });
    });
    expect(result.current.rows).toEqual([{ id: 2 }]);
    expect(result.current.ready).toBe(true);
    expect(result.current.fetching).toBe(false);
  });

  it("silent begin does not raise fetching", () => {
    const { client, wrapper } = harness();
    const { result } = renderHook(
      () =>
        useListSurface<{ id: number }>({
          seed: { rows: [{ id: 1 }], total: 1 },
        }),
      { wrapper },
    );
    let seq = 0;
    act(() => {
      seq = result.current.beginSilent();
    });
    expect(result.current.fetching).toBe(false);
    act(() => {
      result.current.commit(seq, { rows: [{ id: 9 }], total: 1 }, "demo:silent");
    });
    expect(result.current.rows[0]?.id).toBe(9);
    expect(client.getQueryData(["list-surface", "demo:silent"])).toEqual({
      data: [{ id: 9 }],
      total: 1,
    });
  });

  it("clears a previous list error when a replacement request starts", () => {
    const { wrapper } = harness();
    const { result } = renderHook(
      () => useListSurface<{ id: number }>(),
      { wrapper },
    );
    let failed = 0;
    act(() => {
      failed = result.current.begin();
    });
    act(() => {
      result.current.fail(failed, "offline");
    });
    expect(result.current.error).toBe("offline");

    act(() => {
      result.current.begin();
    });
    expect(result.current.error).toBeNull();
    expect(result.current.fetching).toBe(true);
  });

  it("does not cache a request that settles after unmount", () => {
    const { client, wrapper } = harness();
    const { result, unmount } = renderHook(
      () => useListSurface<{ id: number }>(),
      { wrapper },
    );
    let seq = 0;
    act(() => {
      seq = result.current.begin();
    });
    const commit = result.current.commit;
    unmount();

    act(() => {
      commit(seq, { rows: [{ id: 1 }], total: 1 }, "closed:tab");
    });

    expect(client.getQueryData(["list-surface", "closed:tab"])).toBeUndefined();
  });
});
