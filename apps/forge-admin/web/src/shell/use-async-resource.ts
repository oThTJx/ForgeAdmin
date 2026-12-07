import { useCallback, useEffect, useRef, useState } from "react";
import { readResourceCache, writeResourceCache } from "./resource-cache";

export type AsyncResource<T> = {
  data: T;
  /** Any non-silent request in flight; drives the table's refresh overlay. */
  loading: boolean;
  /** First load with no usable data yet; prefer Table loading over full-body gates. */
  initialLoading: boolean;
  error: string | null;
  reload: (options?: { silent?: boolean }) => Promise<void>;
};

/**
 * Lifecycle for a page's primary data source:
 * initial load -> skeleton/loading, refreshes keep the previous data, silent reloads
 * (polling / background / cache revalidate) never flip the visible loading flag.
 * Optional `cacheKey` hydrates from the session resource cache and writes on success.
 */
export function useAsyncResource<T>(
  load: () => Promise<T>,
  initial: T,
  handlers?: {
    onError?: (message: string) => void;
    onSuccess?: (data: T) => void;
    cacheKey?: string;
  },
): AsyncResource<T> {
  const cacheKey = handlers?.cacheKey;
  const cached = cacheKey ? readResourceCache<T>(cacheKey) : null;
  const [data, setData] = useState<T>(() => (cached ? cached.data : initial));
  const [loading, setLoading] = useState(() => !cached);
  const [error, setError] = useState<string | null>(null);
  const loaded = useRef(Boolean(cached));
  const requestSeq = useRef(0);
  const latestHandlers = useRef(handlers);
  latestHandlers.current = handlers;

  const reload = useCallback(
    async (options?: { silent?: boolean }) => {
      const silent = options?.silent ?? false;
      const seq = ++requestSeq.current;
      if (!silent) {
        setLoading(true);
        setError(null);
      }
      try {
        const next = await load();
        if (seq !== requestSeq.current) return;
        setData(next);
        setError(null);
        loaded.current = true;
        const key = latestHandlers.current?.cacheKey;
        if (key) writeResourceCache(key, next);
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
    const key = latestHandlers.current?.cacheKey;
    const hit = key ? readResourceCache<T>(key) : null;
    if (hit) {
      setData(hit.data);
      loaded.current = true;
      setLoading(false);
      setError(null);
      void reload({ silent: true });
      return () => {
        requestSeq.current += 1;
      };
    }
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
