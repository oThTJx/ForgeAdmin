import type { QueryClientConfig } from "@tanstack/react-query";

/**
 * Query observers unsubscribe while a React Activity pane is hidden and
 * resubscribe when it becomes visible again. React Query treats that
 * resubscription as a mount, so page data must not refetch merely because its
 * tab was activated. Explicit reloads and mutations still refetch/invalidate.
 */
export const ADMIN_QUERY_CLIENT_CONFIG: QueryClientConfig = {
  defaultOptions: {
    queries: {
      refetchOnMount: false,
      gcTime: Infinity,
    },
  },
};
