import { useIdentity } from "@/core/auth/identity";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, type ReactNode } from "react";
import {
  registerQueryClient,
  unregisterQueryClient,
} from "@/runtime/query-cache";

const QUERY_SCOPE_USER_KEY = "forge_query_scope_user";

/**
 * TanStack Query survives logout inside the SPA. Clear its in-memory cache
 * whenever a different authenticated identity mounts the shell.
 */
export function QuerySessionScope({ children }: { children: ReactNode }) {
  const queryClient = useQueryClient();
  const { data: identity, isLoading } = useIdentity<{ id?: string }>();

  useEffect(() => {
    registerQueryClient(queryClient);
    return () => unregisterQueryClient(queryClient);
  }, [queryClient]);

  useEffect(() => {
    if (isLoading || !identity?.id) return;
    let previous: string | null = null;
    try {
      previous = sessionStorage.getItem(QUERY_SCOPE_USER_KEY);
    } catch {
      /* private mode */
    }
    if (previous && previous !== identity.id) {
      queryClient.clear();
    }
    try {
      sessionStorage.setItem(QUERY_SCOPE_USER_KEY, identity.id);
    } catch {
      /* private mode */
    }
  }, [identity?.id, isLoading, queryClient]);

  return children;
}
