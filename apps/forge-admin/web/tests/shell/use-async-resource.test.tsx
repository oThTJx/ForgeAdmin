import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { clearResourceCache, writeResourceCache } from "../../src/shell/resource-cache";
import { useAsyncResource } from "../../src/shell/use-async-resource";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

describe("useAsyncResource", () => {
  afterEach(() => {
    clearResourceCache();
  });

  it("reports the first load separately from later refreshes", async () => {
    const load = vi.fn().mockResolvedValue({ value: 1 });
    const { result } = renderHook(() => useAsyncResource(load, { value: 0 }));

    expect(result.current.initialLoading).toBe(true);
    await waitFor(() => expect(result.current.data.value).toBe(1));
    expect(result.current.initialLoading).toBe(false);
    expect(result.current.loading).toBe(false);
  });

  it("keeps data visible while a refresh is in flight", async () => {
    const next = deferred<{ value: number }>();
    const load = vi.fn().mockResolvedValueOnce({ value: 1 }).mockReturnValueOnce(next.promise);
    const { result } = renderHook(() => useAsyncResource(load, { value: 0 }));

    await waitFor(() => expect(result.current.data.value).toBe(1));
    let pending!: Promise<void>;
    act(() => {
      pending = result.current.reload();
    });

    await waitFor(() => expect(result.current.loading).toBe(true));
    expect(result.current.data.value).toBe(1);
    next.resolve({ value: 2 });
    await act(async () => {
      await pending;
    });
    expect(result.current.data.value).toBe(2);
  });

  it("does not flip the loading flag for silent refreshes", async () => {
    const load = vi.fn().mockResolvedValueOnce({ value: 1 });
    const { result } = renderHook(() => useAsyncResource(load, { value: 0 }));

    await waitFor(() => expect(result.current.data.value).toBe(1));
    await result.current.reload({ silent: true });

    expect(result.current.loading).toBe(false);
    expect(result.current.data.value).toBe(1);
  });

  it("surfaces failures and keeps the previous data", async () => {
    const onError = vi.fn();
    const load = vi
      .fn()
      .mockResolvedValueOnce({ value: 1 })
      .mockRejectedValueOnce(new Error("offline"));
    const { result } = renderHook(() =>
      useAsyncResource(load, { value: 0 }, { onError }),
    );

    await waitFor(() => expect(result.current.data.value).toBe(1));
    await act(async () => {
      await result.current.reload();
    });

    expect(result.current.error).toBe("offline");
    expect(result.current.data.value).toBe(1);
    expect(onError).toHaveBeenCalledWith("offline");
  });

  it("ignores results from a superseded loader", async () => {
    const first = deferred<{ value: number }>();
    const second = deferred<{ value: number }>();
    const { result, rerender } = renderHook(
      ({ load }: { load: () => Promise<{ value: number }> }) =>
        useAsyncResource(load, { value: 0 }),
      { initialProps: { load: () => first.promise } },
    );

    rerender({ load: () => second.promise });
    second.resolve({ value: 2 });
    await waitFor(() => expect(result.current.data.value).toBe(2));

    first.resolve({ value: 1 });
    await Promise.resolve();
    expect(result.current.data.value).toBe(2);
  });

  it("clears the previous error before a replacement request settles", async () => {
    const replacement = deferred<{ value: number }>();
    const { result, rerender } = renderHook(
      ({ load }: { load: () => Promise<{ value: number }> }) =>
        useAsyncResource(load, { value: 0 }),
      {
        initialProps: {
          load: () => Promise.reject(new Error("first request failed")),
        },
      },
    );

    await waitFor(() =>
      expect(result.current.error).toBe("first request failed"),
    );
    rerender({ load: () => replacement.promise });

    await waitFor(() => expect(result.current.loading).toBe(true));
    expect(result.current.error).toBeNull();
  });

  it("hydrates from cacheKey and silently refreshes", async () => {
    writeResourceCache("demo:list", { value: 9 });
    const load = vi.fn().mockResolvedValue({ value: 10 });
    const { result, unmount } = renderHook(() =>
      useAsyncResource(load, { value: 0 }, { cacheKey: "demo:list" }),
    );

    expect(result.current.data.value).toBe(9);
    expect(result.current.initialLoading).toBe(false);
    await waitFor(() => expect(result.current.data.value).toBe(10));
    expect(load).toHaveBeenCalled();
    unmount();
  });

  it("writes successful loads into the cache", async () => {
    const load = vi.fn().mockResolvedValue({ value: 3 });
    const { result, unmount } = renderHook(() =>
      useAsyncResource(load, { value: 0 }, { cacheKey: "demo:write" }),
    );
    await waitFor(() => expect(result.current.data.value).toBe(3));
    unmount();

    const secondLoad = vi.fn().mockResolvedValue({ value: 4 });
    const { result: second, unmount: unmountSecond } = renderHook(() =>
      useAsyncResource(secondLoad, { value: 0 }, { cacheKey: "demo:write" }),
    );
    expect(second.current.data.value).toBe(3);
    await waitFor(() => expect(second.current.data.value).toBe(4));
    unmountSecond();
  });

  it("keeps paged cacheKeys isolated across remounts", async () => {
    writeResourceCache("members:list:1:50", { page: 1, rows: ["a"] });
    writeResourceCache("members:list:2:50", { page: 2, rows: ["b"] });

    const loadPage1 = vi.fn().mockResolvedValue({ page: 1, rows: ["a2"] });
    const first = renderHook(() =>
      useAsyncResource(loadPage1, { page: 0, rows: [] as string[] }, {
        cacheKey: "members:list:1:50",
      }),
    );
    expect(first.result.current.data).toEqual({ page: 1, rows: ["a"] });
    await waitFor(() => expect(first.result.current.data.rows).toEqual(["a2"]));
    first.unmount();

    const loadPage2 = vi.fn().mockResolvedValue({ page: 2, rows: ["b2"] });
    const second = renderHook(() =>
      useAsyncResource(loadPage2, { page: 0, rows: [] as string[] }, {
        cacheKey: "members:list:2:50",
      }),
    );
    expect(second.result.current.data).toEqual({ page: 2, rows: ["b"] });
    await waitFor(() => expect(second.result.current.data.rows).toEqual(["b2"]));
    second.unmount();
  });

  it("switches to a new cacheKey when the paged loader identity changes", async () => {
    writeResourceCache("members:list:1:50", { page: 1, rows: ["a"] });
    writeResourceCache("members:list:2:50", { page: 2, rows: ["b"] });

    const { result, rerender, unmount } = renderHook(
      ({
        page,
        load,
      }: {
        page: number;
        load: () => Promise<{ page: number; rows: string[] }>;
      }) =>
        useAsyncResource(load, { page: 0, rows: [] as string[] }, {
          cacheKey: `members:list:${page}:50`,
        }),
      {
        initialProps: {
          page: 1,
          load: () => Promise.resolve({ page: 1, rows: ["a-fresh"] }),
        },
      },
    );

    expect(result.current.data.rows).toEqual(["a"]);
    await waitFor(() => expect(result.current.data.rows).toEqual(["a-fresh"]));

    rerender({
      page: 2,
      load: () => Promise.resolve({ page: 2, rows: ["b-fresh"] }),
    });
    await waitFor(() => expect(result.current.data.rows).toEqual(["b-fresh"]));
    unmount();
  });
});
