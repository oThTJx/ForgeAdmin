import {
  useQueryClient,
  type QueryKey,
} from "@tanstack/react-query";
import { useCallback } from "react";
import { queryPolicy } from "@/core/query/policies";

export type ProTablePage<TRow> = {
  data: TRow[];
  total: number;
};

type UseProTableCacheOptions<TParams extends Record<string, unknown>, TInput, TRow> = {
  keyPrefix: QueryKey;
  selectInput: (params: TParams) => TInput;
  load: (input: TInput) => Promise<ProTablePage<TRow>>;
};

export function useProTableCache<
  TParams extends Record<string, unknown>,
  TInput,
  TRow,
>({
  keyPrefix,
  selectInput,
  load,
}: UseProTableCacheOptions<TParams, TInput, TRow>) {
  const queryClient = useQueryClient();

  const keyFor = useCallback(
    (params: TParams): QueryKey => [...keyPrefix, selectInput(params)],
    [keyPrefix, selectInput],
  );

  const request = useCallback(
    async (params: TParams): Promise<ProTablePage<TRow>> => {
      const queryKey = keyFor(params);
      const cached = queryClient.getQueryData<ProTablePage<TRow>>(queryKey);
      if (cached) return cached;
      const input = selectInput(params);
      return queryClient.fetchQuery<ProTablePage<TRow>>({
        queryKey,
        queryFn: () => load(input),
        ...queryPolicy.page,
      });
    },
    [keyFor, load, queryClient, selectInput],
  );

  const hasCached = useCallback(
    (params: TParams) =>
      queryClient.getQueryData<ProTablePage<TRow>>(keyFor(params)) !== undefined,
    [keyFor, queryClient],
  );

  const clearForReload = useCallback(() => {
    queryClient.removeQueries({ queryKey: keyPrefix });
  }, [keyPrefix, queryClient]);

  return { request, hasCached, clearForReload };
}
