import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useAsyncResource } from "../../src/shell/use-async-resource";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

describe("useAsyncResource", () => {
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
});
