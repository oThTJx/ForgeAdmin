import { adminApi } from "@/runtime/forge-client";
import type {
  AiBudgetAlert,
  AiBudgetPolicy,
  AiBudgetStatus,
  AiConnection,
  AiConnectionTestResponse,
  AiCredentialView,
  AiDiscoverModelsResponse,
  AiInvocationFilter,
  AiInvocationListResponse,
  AiItemsResponse,
  AiModelDeployment,
  AiOverview,
  AiPromptRecord,
  AiProviderPreset,
  AiRateLimitPolicy,
  AiRateLimitPolicyInput,
  AiRouteDefinition,
  AiRouteResolution,
  AiUsageFilter,
  AiUsageListResponse,
} from "./types";

type Client = typeof adminApi;

/** Narrow AI Admin surface — prefer this over reaching into shell helpers. */
export function createAiAdminApi(client: Client = adminApi) {
  return {
    overview: () => client.ai.overview<AiOverview>(),
    listPresets: () => client.ai.listPresets<AiProviderPreset>(),
    listConnections: () => client.ai.listConnections<AiConnection>(),
    upsertConnection: (body: AiConnection, expectedVersion?: number) =>
      client.ai.upsertConnection(body, expectedVersion),
    deleteConnection: (id: string, expectedVersion?: number) =>
      client.ai.deleteConnection(id, expectedVersion),
    testConnection: (id: string) =>
      client.ai.testConnection<AiConnectionTestResponse>(id),
    discoverConnectionModels: (id: string) =>
      client.ai.discoverConnectionModels<AiDiscoverModelsResponse>(id),
    listCredentials: (connectionId: string): Promise<AiItemsResponse<AiCredentialView>> =>
      client.ai.listCredentials<AiCredentialView>(connectionId),
    upsertCredential: (
      connectionId: string,
      body: {
        id: string;
        label: string;
        priority?: number;
        weight?: number;
        enabled?: boolean;
        secret?: string | null;
      },
    ) => client.ai.upsertCredential(connectionId, body),
    deleteCredential: (connectionId: string, credentialId: string) =>
      client.ai.deleteCredential(connectionId, credentialId),
    listModels: () => client.ai.listModels<AiModelDeployment>(),
    upsertModel: (body: AiModelDeployment, expectedVersion?: number) =>
      client.ai.upsertModel(body, expectedVersion),
    deleteModel: (id: string, expectedVersion?: number) =>
      client.ai.deleteModel(id, expectedVersion),
    listRoutes: () => client.ai.listRoutes<AiRouteDefinition>(),
    upsertRoute: (body: AiRouteDefinition, expectedVersion?: number) =>
      client.ai.upsertRoute(body, expectedVersion),
    deleteRoute: (key: string, tenantId?: string | null) =>
      client.ai.deleteRoute(key, tenantId),
    resolveRoute: (key: string, body: { route: string; tenant_id?: string }) =>
      client.ai.resolveRoute<AiRouteResolution>(key, body),
    listRateLimitPolicies: async () => {
      const res = await client.ai.listRateLimitPolicies<
        | AiRateLimitPolicy
        | {
            id: string;
            version: number;
            policy?: {
              requests_per_minute?: number | null;
              tokens_per_minute?: number | null;
              max_concurrency?: number | null;
            };
          }
      >();
      return {
        items: (res.items ?? []).map((item) => {
          const nested = "policy" in item ? item.policy : undefined;
          return {
            id: item.id,
            version: item.version,
            requests_per_minute:
              nested?.requests_per_minute ??
              ("requests_per_minute" in item
                ? item.requests_per_minute
                : null) ??
              null,
            tokens_per_minute:
              nested?.tokens_per_minute ??
              ("tokens_per_minute" in item ? item.tokens_per_minute : null) ??
              null,
            max_concurrency:
              nested?.max_concurrency ??
              ("max_concurrency" in item ? item.max_concurrency : null) ??
              null,
          } satisfies AiRateLimitPolicy;
        }),
      };
    },
    upsertRateLimitPolicy: (body: AiRateLimitPolicyInput) =>
      client.ai.upsertRateLimitPolicy({
        id: body.id,
        expected_version: body.expected_version,
        policy: {
          requests_per_minute: body.requests_per_minute ?? null,
          tokens_per_minute: body.tokens_per_minute ?? null,
          max_concurrency: body.max_concurrency ?? null,
        },
      }),
    deleteRateLimitPolicy: (id: string) => client.ai.deleteRateLimitPolicy(id),
    listBudgetPolicies: () => client.ai.listBudgetPolicies<AiBudgetPolicy>(),
    upsertBudgetPolicy: (body: AiBudgetPolicy & { expected_version?: number }) =>
      client.ai.upsertBudgetPolicy(body),
    deleteBudgetPolicy: (id: string) => client.ai.deleteBudgetPolicy(id),
    listBudgetStatus: () => client.ai.listBudgetStatus<AiBudgetStatus>(),
    listBudgetAlerts: () => client.ai.listBudgetAlerts<AiBudgetAlert>(),
    listPrompts: () => client.ai.listPrompts<AiPromptRecord>(),
    upsertPrompt: (body: AiPromptRecord) => client.ai.upsertPrompt(body),
    deletePrompt: (key: string) => client.ai.deletePrompt(key),
    publishPrompt: (key: string, version: string) => client.ai.publishPrompt(key, version),
    listInvocations: (filter: AiInvocationFilter = {}) =>
      client.ai.listInvocations<AiInvocationListResponse>(filter),
    listUsage: (filter: AiUsageFilter = {}) =>
      client.ai.listUsage<AiUsageListResponse>(filter),
  };
}

export const aiAdminApi = createAiAdminApi();
