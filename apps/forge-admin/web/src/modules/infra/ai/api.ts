import { adminApi } from "@/runtime/forge-client";
import type {
  AiBudgetPolicy,
  AiConnection,
  AiConnectionTestResponse,
  AiCredentialView,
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
    upsertConnection: (body: AiConnection) => client.ai.upsertConnection(body),
    deleteConnection: (id: string) => client.ai.deleteConnection(id),
    testConnection: (id: string) =>
      client.ai.testConnection<AiConnectionTestResponse>(id),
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
    upsertModel: (body: AiModelDeployment) => client.ai.upsertModel(body),
    deleteModel: (id: string) => client.ai.deleteModel(id),
    listRoutes: () => client.ai.listRoutes<AiRouteDefinition>(),
    upsertRoute: (body: AiRouteDefinition) => client.ai.upsertRoute(body),
    deleteRoute: (key: string) => client.ai.deleteRoute(key),
    resolveRoute: (key: string, body: { route: string; tenant_id?: string }) =>
      client.ai.resolveRoute<AiRouteResolution>(key, body),
    listRateLimitPolicies: () =>
      client.ai.listRateLimitPolicies<AiRateLimitPolicy>(),
    upsertRateLimitPolicy: (body: AiRateLimitPolicyInput) =>
      client.ai.upsertRateLimitPolicy(body),
    deleteRateLimitPolicy: (id: string) => client.ai.deleteRateLimitPolicy(id),
    listBudgetPolicies: () => client.ai.listBudgetPolicies<AiBudgetPolicy>(),
    upsertBudgetPolicy: (body: AiBudgetPolicy) => client.ai.upsertBudgetPolicy(body),
    deleteBudgetPolicy: (id: string) => client.ai.deleteBudgetPolicy(id),
    listPrompts: () => client.ai.listPrompts<AiPromptRecord>(),
    upsertPrompt: (body: AiPromptRecord) => client.ai.upsertPrompt(body),
    publishPrompt: (key: string, version: string) => client.ai.publishPrompt(key, version),
    listInvocations: (filter: AiInvocationFilter = {}) =>
      client.ai.listInvocations<AiInvocationListResponse>(filter),
    listUsage: (filter: AiUsageFilter = {}) =>
      client.ai.listUsage<AiUsageListResponse>(filter),
  };
}

export const aiAdminApi = createAiAdminApi();
