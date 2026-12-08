import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

export type ListSurfacePage = {
  current: number;
  pageSize: number;
};

/** In-memory cache shape shared by table surfaces and async resources. */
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

const listSurfaceKey = (cacheKey: string) => ["list-surface", cacheKey] as const;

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
  const queryClient = useQueryClient();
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

  useEffect(
    () => () => {
      seq.current += 1;
    },
    [],
  );

  const hydrate = useCallback((cacheKey: string): boolean => {
    const hit = queryClient.getQueryData<ListSurfaceCachePayload<T>>(
      listSurfaceKey(cacheKey),
    );
    if (!hit) return false;
    const snapshot = fromCachePayload(hit);
    setRows(snapshot.rows);
    setTotal(snapshot.total);
    setReady(true);
    setFetching(false);
    setError(null);
    return true;
  }, [queryClient]);

  const begin = useCallback(() => {
    const next = ++seq.current;
    setFetching(true);
    setError(null);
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
      if (cacheKey) {
        queryClient.setQueryData(
          listSurfaceKey(cacheKey),
          toCachePayload(snapshot),
        );
      }
      return true;
    },
    [queryClient],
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
  };
}

export function readListSurfaceSeed<T>(
  queryClient: QueryClient,
  cacheKey: string,
): ListSurfaceSnapshot<T> | null {
  const hit = queryClient.getQueryData<ListSurfaceCachePayload<T>>(
    listSurfaceKey(cacheKey),
  );
  return hit ? fromCachePayload(hit) : null;
}

export function invalidateListSurface(
  queryClient: QueryClient,
  path: string,
) {
  return queryClient.removeQueries({
    predicate: (query) =>
      query.queryKey[0] === "list-surface" &&
      typeof query.queryKey[1] === "string" &&
      query.queryKey[1].startsWith(path),
  });
}
