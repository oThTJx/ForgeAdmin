import { useCallback, useEffect, useRef, useState } from "react";

export type AsyncResource<T> = {
  data: T;
  /** Any non-silent request in flight; drives the table's refresh overlay. */
  loading: boolean;
  /** First load with no data yet; render the content-shaped skeleton. */
  initialLoading: boolean;
  error: string | null;
  reload: (options?: { silent?: boolean }) => Promise<void>;
};

/**
 * Lifecycle for a page's primary data source:
 * initial load -> skeleton, refreshes keep the previous data, silent reloads
 * (polling / background) never flip the visible loading flag.
 */
export function useAsyncResource<T>(
  load: () => Promise<T>,
  initial: T,
  handlers?: { onError?: (message: string) => void; onSuccess?: (data: T) => void },
): AsyncResource<T> {
  const [data, setData] = useState<T>(initial);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const loaded = useRef(false);
  const requestSeq = useRef(0);
  const latestHandlers = useRef(handlers);
  latestHandlers.current = handlers;

  const reload = useCallback(
    async (options?: { silent?: boolean }) => {
      const silent = options?.silent ?? false;
      const seq = ++requestSeq.current;
      if (!silent) setLoading(true);
      try {
        const next = await load();
        if (seq !== requestSeq.current) return;
        setData(next);
        setError(null);
        loaded.current = true;
        latestHandlers.current?.onSuccess?.(next);
      } catch (reason) {
        if (seq !== requestSeq.current) return;
        const text = reason instanceof Error ? reason.message : String(reason);
        setError(text);
        if (!silent) latestHandlers.current?.onError?.(text);
      } finally {
        if (seq === requestSeq.current && !silent) setLoading(false);
      }
    },
    [load],
  );

  useEffect(() => {
    void reload();
    return () => {
      requestSeq.current += 1;
    };
  }, [reload]);

  return {
    data,
    loading,
    initialLoading: !loaded.current && !error,
    error,
    reload,
  };
}
