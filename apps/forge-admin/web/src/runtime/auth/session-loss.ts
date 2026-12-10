import type { AdminApiClient } from "@/core/http/client";
import type { QueryClient } from "@tanstack/react-query";

export type SessionLossDeps = {
  client: Pick<AdminApiClient, "resetUnauthorizedLatch">;
  queryClient: QueryClient;
  navigate: (to: string, opts?: { replace?: boolean }) => void;
  clearSessionHint: () => void;
  clearQueryCache: () => void;
  invalidateMe: () => void;
};

/**
 * Mid-session 401 handler. Dependency-injected so `core/http` never imports the shell.
 * The HTTP client already latches `notifyUnauthorized` to one call; do not reset
 * that latch here or a burst of 401s would bounce login repeatedly.
 */
export function createSessionLoss(deps: SessionLossDeps) {
  return function handleUnauthorized() {
    deps.clearSessionHint();
    deps.invalidateMe();
    deps.clearQueryCache();
    deps.queryClient.clear();
    deps.navigate("/login", { replace: true });
  };
}
