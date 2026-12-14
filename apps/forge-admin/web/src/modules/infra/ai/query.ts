import type { QueryClient } from "@tanstack/react-query";
import { adminQueryKeys } from "@/core/query/keys";

/** Invalidate only the overview snapshot. */
export function invalidateAiOverview(client: QueryClient) {
  return client.invalidateQueries({ queryKey: adminQueryKeys.ai.overview() });
}

/** Connection list + optional detail/credentials for one connection. */
export function invalidateAiConnectionTree(
  client: QueryClient,
  connectionId?: string,
) {
  const tasks = [client.invalidateQueries({ queryKey: adminQueryKeys.ai.connections() })];
  if (connectionId) {
    tasks.push(
      client.invalidateQueries({ queryKey: adminQueryKeys.ai.connection(connectionId) }),
      client.invalidateQueries({
        queryKey: adminQueryKeys.ai.credentials(connectionId),
      }),
    );
  }
  return Promise.all(tasks);
}

export function invalidateAiModels(
  client: QueryClient,
  filter: { operation?: string; connection_id?: string } = {},
) {
  return client.invalidateQueries({ queryKey: adminQueryKeys.ai.models(filter) });
}

export function invalidateAiRoutes(
  client: QueryClient,
  filter: { tenant_id?: string } = {},
) {
  return client.invalidateQueries({ queryKey: adminQueryKeys.ai.routes(filter) });
}

export function invalidateAiBudgetPolicies(client: QueryClient) {
  return Promise.all([
    client.invalidateQueries({ queryKey: adminQueryKeys.ai.budgetPolicies() }),
    client.invalidateQueries({ queryKey: adminQueryKeys.ai.budgetStatus() }),
    client.invalidateQueries({ queryKey: adminQueryKeys.ai.budgetAlerts() }),
  ]);
}

export function invalidateAiPrompts(client: QueryClient, key?: string) {
  const tasks = [client.invalidateQueries({ queryKey: adminQueryKeys.ai.prompts() })];
  if (key) {
    tasks.push(
      client.invalidateQueries({ queryKey: adminQueryKeys.ai.promptVersions(key) }),
    );
  }
  return Promise.all(tasks);
}

export function invalidateAiInvocations(
  client: QueryClient,
  filter: Parameters<typeof adminQueryKeys.ai.invocations>[0] = {},
) {
  return client.invalidateQueries({ queryKey: adminQueryKeys.ai.invocations(filter) });
}

export function invalidateAiUsage(
  client: QueryClient,
  filter: Parameters<typeof adminQueryKeys.ai.usage>[0] = {},
) {
  return client.invalidateQueries({ queryKey: adminQueryKeys.ai.usage(filter) });
}
