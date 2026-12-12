import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQuery } from "@tanstack/react-query";
import { adminApi } from "@/runtime/forge-client";

const UNREAD_REFETCH_MS = 30_000;

/** Live unread count for menu badge / document title (TanStack Query only). */
export function useMessagingUnreadCount(enabled = true) {
  return useQuery({
    queryKey: adminQueryKeys.messaging.unreadCount(),
    queryFn: async () => {
      const body = await adminApi.messagingInbox({ page: 1, pageSize: 1 });
      return body.unread ?? 0;
    },
    enabled,
    ...queryPolicy.live,
    refetchInterval: UNREAD_REFETCH_MS,
  });
}
