import {
  keepPreviousData,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { ListFilterValues } from "@/core/query/list-filters";
import {
  invalidateResourceLists,
  pruneListPages,
  resourceListKey,
  type ResourceListInput,
  type ResourceSort,
} from "@/core/query/resource-keys";
import type { CrudResource } from "@/core/resources/resource-registry";

export type CrudListSnapshot<T> = {
  rows: T[];
  total: number;
};

export type CrudListLoad<T> = (
  input: ResourceListInput,
) => Promise<CrudListSnapshot<T>>;

export type UseCrudListResult<T> = {
  rows: T[];
  total: number;
  /** True while a fetch is in flight (includes placeholder keep-previous). */
  loading: boolean;
  fetching: boolean;
  initialLoading: boolean;
  error: string | null;
  page: number;
  pageSize: number;
  setPage: (page: number) => void;
  setPageSize: (pageSize: number) => void;
  filters: ListFilterValues;
  setFilters: (filters: ListFilterValues) => void;
  q: string | undefined;
  setSearch: (q: string | undefined) => void;
  sort: ResourceSort | undefined;
  setSort: (sort: ResourceSort | undefined) => void;
  selection: string[];
  setSelection: (ids: string[]) => void;
  input: ResourceListInput;
  /**
   * Apply a search/filter commit (and optional sort). Always resets to page 1
   * unless `page` is provided explicitly.
   */
  applyQuery: (next: {
    q?: string | undefined;
    filters: ListFilterValues;
    sort?: ResourceSort | undefined;
    page?: number;
    pageSize?: number;
  }) => void;
  refetch: () => void;
  invalidate: () => void;
};

/**
 * Resource-scoped list state + TanStack Query fetch.
 * Callers supply `load` so tree / fixed-filter pipelines stay page-local.
 *
 * Ownership:
 * - page / pageSize → `setPage` / `setPageSize` (pagination UI only)
 * - sort → `setSort` (column header only)
 * - q / filters → `applyQuery` (search submit / reset / saved-view apply)
 */
export function useCrudList<T>(
  resource: CrudResource,
  initial: ResourceListInput,
  load: CrudListLoad<T>,
): UseCrudListResult<T> {
  const queryClient = useQueryClient();
  const [page, setPageState] = useState(initial.page);
  const [pageSize, setPageSizeState] = useState(
    initial.pageSize || resource.pageSize,
  );
  const [filters, setFiltersState] = useState<ListFilterValues>(
    () => ({ ...(initial.filters ?? {}) }),
  );
  const [q, setSearch] = useState<string | undefined>(initial.q);
  const [sort, setSort] = useState<ResourceSort | undefined>(initial.sort);
  const [selection, setSelection] = useState<string[]>([]);
  const tree = initial.tree;

  const input = useMemo<ResourceListInput>(
    () => ({
      page,
      pageSize,
      q,
      filters,
      sort,
      tree,
    }),
    [filters, page, pageSize, q, sort, tree],
  );

  const queryKey = resourceListKey(resource.schemaId, input);
  const query = useQuery({
    queryKey,
    queryFn: () => load(input),
    retry: false,
    placeholderData: keepPreviousData,
  });

  useEffect(() => {
    pruneListPages(queryClient, resource.schemaId, queryKey);
  }, [queryClient, queryKey, resource.schemaId]);

  const setPage = useCallback((next: number) => {
    setPageState(next);
  }, []);

  const setPageSize = useCallback((next: number) => {
    setPageSizeState(next);
    setPageState(1);
  }, []);

  const setFilters = useCallback((next: ListFilterValues) => {
    setFiltersState(next);
    setPageState(1);
  }, []);

  const applyQuery = useCallback(
    (next: {
      q?: string | undefined;
      filters: ListFilterValues;
      sort?: ResourceSort | undefined;
      page?: number;
      pageSize?: number;
    }) => {
      setSearch(next.q);
      setFiltersState(next.filters);
      if ("sort" in next) setSort(next.sort);
      if (next.pageSize != null) setPageSizeState(next.pageSize);
      setPageState(next.page ?? 1);
    },
    [],
  );

  const refetch = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey });
  }, [queryClient, queryKey]);

  const invalidate = useCallback(() => {
    void invalidateResourceLists(queryClient, resource.schemaId);
  }, [queryClient, resource.schemaId]);

  return {
    rows: query.data?.rows ?? [],
    total: query.data?.total ?? 0,
    loading: query.isFetching,
    fetching: query.isFetching,
    initialLoading: query.isPending,
    error: query.error
      ? query.error instanceof Error
        ? query.error.message
        : String(query.error)
      : null,
    page,
    pageSize,
    setPage,
    setPageSize,
    filters,
    setFilters,
    q,
    setSearch,
    sort,
    setSort,
    selection,
    setSelection,
    input,
    applyQuery,
    refetch,
    invalidate,
  };
}

export function useInvalidateCrudList(resourceId: string) {
  const queryClient = useQueryClient();
  return useCallback(
    () => invalidateResourceLists(queryClient, resourceId),
    [queryClient, resourceId],
  );
}
