import type { QueryClient } from "@tanstack/react-query";

let activeClient: QueryClient | null = null;

export function registerQueryClient(client: QueryClient) {
  activeClient = client;
}

export function unregisterQueryClient(client: QueryClient) {
  if (activeClient === client) activeClient = null;
}

/** Used by non-React auth/tab lifecycle code to discard page-owned data. */
export function clearQueryCache() {
  activeClient?.clear();
}

/**
 * Mark cached data stale without throwing it away.
 *
 * Refreshing a tab must not wipe the cache of the tabs the user cannot see:
 * keep-alive panes stay mounted, so `clear()` forces every one of them to
 * refetch in the background. Invalidation keeps the data on screen and, with
 * `type: "active"`, only currently subscribed (visible) observers refetch.
 */
export function invalidateActiveQueries() {
  void activeClient?.invalidateQueries({ type: "active" });
}

/** Alias used by tab refresh — same active-observer scope. */
export function invalidateTabQueries(_path?: string) {
  invalidateActiveQueries();
}
