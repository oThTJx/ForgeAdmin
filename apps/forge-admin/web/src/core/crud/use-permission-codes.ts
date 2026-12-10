import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQuery } from "@tanstack/react-query";
import { useCallback } from "react";
import { crudHttp } from "@/core/crud/http";

export function usePermissionCodes() {
  const query = useQuery({
    queryKey: adminQueryKeys.permissions.codes(),
    queryFn: () =>
      crudHttp()
        .get<{ data: string[] }>("/admin/permission-codes")
        .then((body) => body.data ?? []),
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
