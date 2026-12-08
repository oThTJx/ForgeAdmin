import {
  keepPreviousData,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useCallback } from "react";
import {
  invalidateResourceLists,
  resourceListKey,
  type ResourceListInput,
} from "@/admin/query/resource-keys";

export type CrudListSnapshot<T> = {
  rows: T[];
  total: number;
};

export function useCrudList<T>({
  resourceId,
  input,
  load,
}: {
  resourceId: string;
  input: ResourceListInput;
  load: (input: ResourceListInput) => Promise<CrudListSnapshot<T>>;
}) {
  const queryClient = useQueryClient();
  const queryKey = resourceListKey(resourceId, input);
  const query = useQuery({
    queryKey,
    queryFn: () => load(input),
    retry: false,
    placeholderData: keepPreviousData,
  });
  const reload = useCallback(
    () => queryClient.invalidateQueries({ queryKey }),
    [queryClient, queryKey],
  );
  return {
    rows: query.data?.rows ?? [],
    total: query.data?.total ?? 0,
    fetching: query.isFetching,
    initialLoading: query.isPending,
    error: query.error
      ? query.error instanceof Error
        ? query.error.message
        : String(query.error)
      : null,
    reload,
  };
}

export function useInvalidateCrudList(resourceId: string) {
  const queryClient = useQueryClient();
  return useCallback(
    () => invalidateResourceLists(queryClient, resourceId),
    [queryClient, resourceId],
  );
}
