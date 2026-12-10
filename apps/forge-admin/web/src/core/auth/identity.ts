import { useQuery } from "@tanstack/react-query";
import type { Identity } from "@/core/auth/provider";
import { hasSessionHint } from "@/core/auth/session-hint";
import {
  IDENTITY_QUERY_KEY,
  IDENTITY_STALE_TIME_MS,
  loadShellIdentity,
  type ShellIdentity,
} from "@/core/auth/identity-query";

/**
 * Session identity is shared shell data, not page data. Shares the
 * `["identity"]` query with `AuthProvider` so Activity pane resume does not
 * refetch while `staleTime` holds.
 */
export function useIdentity<TData = ShellIdentity>() {
  return useQuery({
    queryKey: IDENTITY_QUERY_KEY,
    queryFn: loadShellIdentity,
    staleTime: IDENTITY_STALE_TIME_MS,
    refetchOnMount: false,
    retry: false,
    enabled: hasSessionHint(),
  }) as ReturnType<typeof useQuery<TData extends Identity ? TData : ShellIdentity>>;
}
