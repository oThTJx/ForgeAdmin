import type { QueryClientConfig } from "@tanstack/react-query";

/**
 * Query observers unsubscribe while a React Activity pane is hidden and
 * resubscribe when it becomes visible again. React Query treats that
 * resubscription as a mount, so page data must not refetch merely because its
 * tab was activated. Explicit reloads and mutations still refetch/invalidate.
 *
 * Keep-alive leaves observers subscribed for every visited tab. Focus and
 * reconnect refetch only look at those fields (not mount), so one Alt-Tab would
 * otherwise reissue 8–20 queries at once. Disable both; pages that need live
 * data use `live` policy / polling instead.
 */
export const ADMIN_QUERY_CLIENT_CONFIG: QueryClientConfig = {
  defaultOptions: {
    queries: {
      refetchOnMount: false,
      refetchOnWindowFocus: false,
      refetchOnReconnect: false,
      // Bound inactive keep-alive cache growth; pages that need sticky data
      // override via queryPolicy.
      gcTime: 10 * 60_000,
    },
  },
};
