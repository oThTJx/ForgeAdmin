import { useCallback, useRef, useState } from "react";
import { readResourceCache, writeResourceCache } from "./resource-cache";

export type ListSurfacePage = {
  current: number;
  pageSize: number;
};

/**
 * On-disk/session cache shape (kept as `{ data, total }` for compatibility with
 * existing CRUD / async-resource entries).
 */
export type ListSurfaceCachePayload<T> = {
  data: T[];
  total: number;
};

export type ListSurfaceSnapshot<T> = {
  rows: T[];
  total: number;
};

function toCachePayload<T>(snapshot: ListSurfaceSnapshot<T>): ListSurfaceCachePayload<T> {
  return { data: snapshot.rows, total: snapshot.total };
}

function fromCachePayload<T>(payload: ListSurfaceCachePayload<T>): ListSurfaceSnapshot<T> {
  return { rows: payload.data, total: payload.total };
}

/**
 * Shared list-surface state for admin tables/cards.
 *
 * Contract (chrome-stable + no height flash):
 * - `ready=false` until the first successful cache/network paint
 * - while `!ready || fetching` and no rows, UI must show pending slot (not empty copy)
 * - `begin/commit/fail` are seq-guarded so StrictMode / overlapping reloads cannot
 *   clear fetching before the latest result lands
 */
export function useListSurface<T>(options?: {
  initialPageSize?: number;
  seed?: ListSurfaceSnapshot<T> | null;
}) {
  const seed = options?.seed ?? null;
  const [rows, setRows] = useState<T[]>(() => seed?.rows ?? []);
  const [total, setTotal] = useState(() => seed?.total ?? 0);
  const [page, setPage] = useState<ListSurfacePage>({
    current: 1,
    pageSize: options?.initialPageSize ?? 20,
  });
  const [fetching, setFetching] = useState(() => !seed);
  const [ready, setReady] = useState(() => Boolean(seed));
  const [error, setError] = useState<string | null>(null);
  const seq = useRef(0);

  const pending = (!ready || fetching) && rows.length === 0;

  const hydrate = useCallback((cacheKey: string): boolean => {
    const hit = readResourceCache<ListSurfaceCachePayload<T>>(cacheKey);
    if (!hit) return false;
    const snapshot = fromCachePayload(hit.data);
    setRows(snapshot.rows);
    setTotal(snapshot.total);
    setReady(true);
    setFetching(false);
    setError(null);
    return true;
  }, []);

  const begin = useCallback(() => {
    const next = ++seq.current;
    setFetching(true);
    return next;
  }, []);

  /** Bump the request seq without flipping the visible fetching flag (SWR revalidate). */
  const beginSilent = useCallback(() => ++seq.current, []);

  const commit = useCallback(
    (
      requestSeq: number,
      snapshot: ListSurfaceSnapshot<T>,
      cacheKey?: string,
    ) => {
      if (requestSeq !== seq.current) return false;
      setRows(snapshot.rows);
      setTotal(snapshot.total);
      setReady(true);
      setFetching(false);
      setError(null);
      if (cacheKey) writeResourceCache(cacheKey, toCachePayload(snapshot));
      return true;
    },
    [],
  );

  const fail = useCallback((requestSeq: number, message: string, clearRows = true) => {
    if (requestSeq !== seq.current) return false;
    setError(message);
    setReady(true);
    setFetching(false);
    if (clearRows) {
      setRows([]);
      setTotal(0);
    }
    return true;
  }, []);

  const softPaint = useCallback((snapshot: ListSurfaceSnapshot<T>) => {
    setRows(snapshot.rows);
    setTotal(snapshot.total);
    setReady(true);
    setFetching(false);
    setError(null);
  }, []);

  const isCurrent = useCallback((requestSeq: number) => requestSeq === seq.current, []);

  return {
    rows,
    total,
    page,
    setPage,
    fetching,
    ready,
    pending,
    error,
    setError,
    hydrate,
    begin,
    beginSilent,
    commit,
    fail,
    softPaint,
    isCurrent,
  };
}

export function readListSurfaceSeed<T>(
  cacheKey: string,
): ListSurfaceSnapshot<T> | null {
  const hit = readResourceCache<ListSurfaceCachePayload<T>>(cacheKey);
  return hit ? fromCachePayload(hit.data) : null;
}
