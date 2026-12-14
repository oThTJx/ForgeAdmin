import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { crudHttp } from "@/core/crud/http";
import { adminQueryKeys } from "@/core/query/keys";
import { useIdentity } from "@/core/auth/identity";

export type MemberRow = {
  id: string;
  nickname?: string;
  mobile?: string | null;
  email?: string | null;
};

/**
 * Resolve member display names for ids shown in custom tables.
 * Requires `member.read`; falls back to the raw id when denied.
 */
export function useMemberLabels(ids: ReadonlyArray<string | null | undefined>) {
  const permissions = useIdentity().data?.permissions ?? [];
  const canRead = permissions.includes("*") || permissions.includes("member.read");
  const unique = useMemo(
    () => [...new Set(ids.filter((id): id is string => Boolean(id)))].sort(),
    [ids],
  );
  const query = useQuery({
    queryKey: adminQueryKeys.members.byIds(unique),
    queryFn: async () => {
      const res = await crudHttp().get<{ data: MemberRow[] }>(
        `/admin/members?ids=${encodeURIComponent(unique.join(","))}`,
      );
      return res.data ?? [];
    },
    enabled: canRead && unique.length > 0,
  });
  return useMemo(
    () =>
      new Map(
        (query.data ?? []).map((member) => [
          member.id,
          member.nickname?.trim() || member.mobile || member.email || member.id,
        ]),
      ),
    [query.data],
  );
}
