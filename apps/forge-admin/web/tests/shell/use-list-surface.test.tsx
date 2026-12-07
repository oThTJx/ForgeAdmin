import { act, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { clearResourceCache, writeResourceCache } from "../../src/shell/resource-cache";
import { useListSurface } from "../../src/shell/use-list-surface";

describe("useListSurface", () => {
  it("seeds from cache and stays ready without pending", () => {
    writeResourceCache("demo:list", { data: [{ id: 1 }], total: 1 });
    const { result, unmount } = renderHook(() =>
      useListSurface<{ id: number }>({
        seed: { rows: [{ id: 1 }], total: 1 },
      }),
    );
    expect(result.current.ready).toBe(true);
    expect(result.current.pending).toBe(false);
    expect(result.current.rows).toEqual([{ id: 1 }]);
    unmount();
    clearResourceCache();
  });

  it("ignores superseded commits", () => {
    const { result } = renderHook(() => useListSurface<{ id: number }>());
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
    const { result } = renderHook(() =>
      useListSurface<{ id: number }>({
        seed: { rows: [{ id: 1 }], total: 1 },
      }),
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
    clearResourceCache();
  });
});
