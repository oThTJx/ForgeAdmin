import { adminApi } from "@/runtime/forge-client";
import type {
  AiBudgetPolicy,
  AiConnection,
  AiCredentialView,
  AiInvocationFilter,
  AiListEnvelope,
  AiModelDeployment,
  AiOverview,
  AiPromptRecord,
  AiRateLimitPolicy,
  AiRouteDefinition,
  AiUsageFilter,
} from "./types";

type Client = typeof adminApi;

/** Narrow AI Admin surface — prefer this over reaching into shell helpers. */
export function createAiAdminApi(client: Client = adminApi) {
  return {
    overview: () => client.ai.overview() as Promise<AiOverview>,
    listConnections: () =>
      client.ai.listConnections() as Promise<AiListEnvelope<AiConnection>>,
    upsertConnection: (body: AiConnection) => client.ai.upsertConnection(body),
    deleteConnection: (id: string) => client.ai.deleteConnection(id),
    testConnection: (id: string) => client.ai.testConnection(id),
    listCredentials: (connectionId: string) =>
      client.ai.listCredentials(connectionId) as Promise<AiListEnvelope<AiCredentialView>>,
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
    listModels: () => client.ai.listModels() as Promise<AiListEnvelope<AiModelDeployment>>,
    upsertModel: (body: AiModelDeployment) => client.ai.upsertModel(body),
    deleteModel: (id: string) => client.ai.deleteModel(id),
    listRoutes: () => client.ai.listRoutes() as Promise<AiListEnvelope<AiRouteDefinition>>,
    upsertRoute: (body: AiRouteDefinition) => client.ai.upsertRoute(body),
    deleteRoute: (key: string) => client.ai.deleteRoute(key),
    resolveRoute: (key: string, body?: Record<string, unknown>) =>
      client.ai.resolveRoute(key, body ?? {}),
    listRateLimitPolicies: () =>
      client.ai.listRateLimitPolicies() as Promise<AiListEnvelope<AiRateLimitPolicy>>,
    upsertRateLimitPolicy: (body: AiRateLimitPolicy & { id: string }) =>
      client.ai.upsertRateLimitPolicy(body),
    deleteRateLimitPolicy: (id: string) => client.ai.deleteRateLimitPolicy(id),
    listBudgetPolicies: () =>
      client.ai.listBudgetPolicies() as Promise<AiListEnvelope<AiBudgetPolicy>>,
    upsertBudgetPolicy: (body: AiBudgetPolicy) => client.ai.upsertBudgetPolicy(body),
    deleteBudgetPolicy: (id: string) => client.ai.deleteBudgetPolicy(id),
    listPrompts: () => client.ai.listPrompts() as Promise<AiListEnvelope<AiPromptRecord>>,
    upsertPrompt: (body: AiPromptRecord) => client.ai.upsertPrompt(body),
    publishPrompt: (key: string, version: string) => client.ai.publishPrompt(key, version),
    listInvocations: (filter: AiInvocationFilter = {}) =>
      client.ai.listInvocations(filter) as Promise<
        AiListEnvelope<import("./types").AiInvocationView> & { total?: number }
      >,
    listUsage: (filter: AiUsageFilter = {}) =>
      client.ai.listUsage(filter) as Promise<
        AiListEnvelope<import("./types").AiUsageBucket>
      >,
  };
}

export const aiAdminApi = createAiAdminApi();
