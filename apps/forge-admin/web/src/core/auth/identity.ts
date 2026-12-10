import { useGetIdentity } from "@refinedev/core";
import type { Identity } from "@/core/auth/provider";

const IDENTITY_STALE_TIME_MS = 5 * 60_000;

/**
 * Session identity is shared shell data, not page data. Keep it fresh across
 * tab activation while still allowing a bounded background refresh.
 */
export function useIdentity<TData = Identity>() {
  return useGetIdentity<TData>({
    queryOptions: {
      staleTime: IDENTITY_STALE_TIME_MS,
      refetchOnMount: false,
    },
  });
}
