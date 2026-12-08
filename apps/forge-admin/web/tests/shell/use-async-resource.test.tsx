import {
  QueryClient,
  QueryClientProvider,
  type QueryKey,
} from "@tanstack/react-query";
import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { Activity, type ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { ADMIN_QUERY_CLIENT_CONFIG } from "../../src/shell/query-client";
import { useAsyncResource } from "../../src/shell/use-async-resource";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function queryHarness() {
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

describe("useAsyncResource", () => {
  it("reports the first load separately from later refreshes", async () => {
    const { wrapper } = queryHarness();
    const load = vi.fn().mockResolvedValue({ value: 1 });
    const { result } = renderHook(
      () => useAsyncResource(["first"], load, { value: 0 }),
      { wrapper },
    );

    expect(result.current.initialLoading).toBe(true);
    await waitFor(() => expect(result.current.data.value).toBe(1));
    expect(result.current.initialLoading).toBe(false);
    expect(result.current.loading).toBe(false);
  });

  it("keeps data visible while a refresh is in flight", async () => {
    const { wrapper } = queryHarness();
    const next = deferred<{ value: number }>();
    const load = vi
      .fn()
      .mockResolvedValueOnce({ value: 1 })
      .mockReturnValueOnce(next.promise);
    const { result } = renderHook(
      () => useAsyncResource(["refresh"], load, { value: 0 }),
      { wrapper },
    );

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
    const { wrapper } = queryHarness();
    const load = vi.fn().mockResolvedValue({ value: 1 });
    const { result } = renderHook(
      () => useAsyncResource(["silent"], load, { value: 0 }),
      { wrapper },
    );

    await waitFor(() => expect(result.current.data.value).toBe(1));
    await result.current.reload({ silent: true });
    expect(result.current.loading).toBe(false);
  });

  it("surfaces failures and keeps previous query data", async () => {
    const { wrapper } = queryHarness();
    const onError = vi.fn();
    const load = vi
      .fn()
      .mockResolvedValueOnce({ value: 1 })
      .mockRejectedValueOnce(new Error("offline"));
    const { result } = renderHook(
      () => useAsyncResource(["error"], load, { value: 0 }, { onError }),
      { wrapper },
    );

    await waitFor(() => expect(result.current.data.value).toBe(1));
    await act(async () => {
      await result.current.reload();
    });
    expect(result.current.error).toBe("offline");
    expect(result.current.data.value).toBe(1);
    expect(onError).toHaveBeenCalledWith("offline");
  });

  it("uses the query key to supersede an older request", async () => {
    const { wrapper } = queryHarness();
    const first = deferred<{ value: number }>();
    const second = deferred<{ value: number }>();
    const { result, rerender } = renderHook(
      ({
        queryKey,
        load,
      }: {
        queryKey: QueryKey;
        load: () => Promise<{ value: number }>;
      }) => useAsyncResource(queryKey, load, { value: 0 }),
      {
        initialProps: { queryKey: ["race", 1], load: () => first.promise },
        wrapper,
      },
    );

    rerender({ queryKey: ["race", 2], load: () => second.promise });
    second.resolve({ value: 2 });
    await waitFor(() => expect(result.current.data.value).toBe(2));
    first.resolve({ value: 1 });
    await Promise.resolve();
    expect(result.current.data.value).toBe(2);
  });

  it("hydrates a remount from the query cache", async () => {
    const { client, wrapper } = queryHarness();
    const firstLoad = vi.fn().mockResolvedValue({ value: 3 });
    const first = renderHook(
      () => useAsyncResource(["cache"], firstLoad, { value: 0 }),
      { wrapper },
    );
    await waitFor(() => expect(first.result.current.data.value).toBe(3));
    first.unmount();

    const secondLoad = vi.fn(() => new Promise<{ value: number }>(() => {}));
    const second = renderHook(
      () => useAsyncResource(["cache"], secondLoad, { value: 0 }),
      { wrapper },
    );
    expect(second.result.current.data.value).toBe(3);
    expect(second.result.current.initialLoading).toBe(false);
    expect(client.getQueryData(["cache"])).toEqual({ value: 3 });
  });

  it("does not refetch when a hidden Activity becomes visible again", async () => {
    const { client } = queryHarness();
    const load = vi.fn().mockResolvedValue({ value: 1 });

    function ResourceProbe() {
      const resource = useAsyncResource(["activity"], load, { value: 0 });
      return <span>{resource.data.value}</span>;
    }

    const tree = (mode: "visible" | "hidden") => (
      <QueryClientProvider client={client}>
        <Activity mode={mode}>
          <ResourceProbe />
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

  it("retains tab data beyond the default query garbage-collection window", async () => {
    const { client } = queryHarness();
    const load = vi.fn().mockResolvedValue({ value: 1 });

    function ResourceProbe() {
      const resource = useAsyncResource(["retained"], load, { value: 0 });
      return <span>{resource.data.value}</span>;
    }

    const tree = (mode: "visible" | "hidden") => (
      <QueryClientProvider client={client}>
        <Activity mode={mode}>
          <ResourceProbe />
        </Activity>
      </QueryClientProvider>
    );

    const view = render(tree("visible"));
    await waitFor(() => expect(screen.getByText("1")).toBeTruthy());
    vi.useFakeTimers();
    try {
      view.rerender(tree("hidden"));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(6 * 60_000);
      });
      view.rerender(tree("visible"));
      await act(async () => {
        await Promise.resolve();
      });
      expect(load).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
});
