import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { adminApi } from "@/runtime/forge-client";
import { useQuery } from "@tanstack/react-query";
import { useCallback } from "react";

export function usePermissionCodes() {
  const query = useQuery({
    queryKey: adminQueryKeys.permissions.codes(),
    queryFn: () => adminApi.permissionCodes().then((body) => body.data ?? []),
    ...queryPolicy.reference,
  });
  const { refetch } = query;
  const reload = useCallback(async () => {
    await refetch();
  }, [refetch]);

  return {
    codes: query.data ?? [],
    loading: query.isPending,
    reload,
  };
}
