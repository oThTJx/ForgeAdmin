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
