import {
  useQuery,
  useQueryClient,
  type QueryKey,
} from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

export type AsyncResource<T> = {
  data: T;
  /** Any visible request in flight; silent revalidation never sets this. */
  loading: boolean;
  /** First load with no usable query data yet. */
  initialLoading: boolean;
  error: string | null;
  reload: (options?: { silent?: boolean }) => Promise<void>;
};

/**
 * Page resource lifecycle backed by TanStack Query.
 *
 * The query key must encode every input that changes the response. TanStack
 * owns deduplication, cache retention, cancellation and stale revalidation;
 * this hook only adapts query state to the Admin page loading contract.
 */
export function useAsyncResource<T>(
  queryKey: QueryKey,
  load: () => Promise<T>,
  initial: T,
  handlers?: {
    onError?: (message: string) => void;
    onSuccess?: (data: T) => void;
  },
): AsyncResource<T> {
  const queryClient = useQueryClient();
  const [visibleLoading, setVisibleLoading] = useState(false);
  const latestHandlers = useRef(handlers);
  latestHandlers.current = handlers;
  const lastSuccessAt = useRef(0);
  const lastInitialErrorAt = useRef(0);

  const query = useQuery({
    queryKey,
    queryFn: load,
    retry: false,
    refetchOnMount: "always",
    staleTime: 30_000,
  });

  useEffect(() => {
    if (!query.data || query.dataUpdatedAt === lastSuccessAt.current) return;
    lastSuccessAt.current = query.dataUpdatedAt;
    latestHandlers.current?.onSuccess?.(query.data);
  }, [query.data, query.dataUpdatedAt]);

  useEffect(() => {
    if (!query.error || query.data !== undefined) return;
    if (query.errorUpdatedAt === lastInitialErrorAt.current) return;
    lastInitialErrorAt.current = query.errorUpdatedAt;
    const message =
      query.error instanceof Error ? query.error.message : String(query.error);
    latestHandlers.current?.onError?.(message);
  }, [query.data, query.error, query.errorUpdatedAt]);

  const reload = useCallback(
    async (options?: { silent?: boolean }) => {
      const silent = options?.silent ?? false;
      if (!silent) setVisibleLoading(true);
      try {
        await queryClient.fetchQuery({
          queryKey,
          queryFn: load,
          staleTime: 0,
        });
      } catch (reason) {
        if (!silent) {
          const message =
            reason instanceof Error ? reason.message : String(reason);
          latestHandlers.current?.onError?.(message);
        }
      } finally {
        if (!silent) setVisibleLoading(false);
      }
    },
    [load, queryClient, queryKey],
  );

  return {
    data: query.data ?? initial,
    loading: visibleLoading || query.isPending,
    initialLoading: query.isPending && query.data === undefined,
    error: query.error
      ? query.error instanceof Error
        ? query.error.message
        : String(query.error)
      : null,
    reload,
  };
}
