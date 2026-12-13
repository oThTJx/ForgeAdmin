/** Typed UI DTOs for unified AI Admin HTTP (`/admin/ai/*`). */

export type AiEffectiveRouteStatus = "ready" | "blocked";

export type AiEffectiveConfiguredTarget = {
  deployment_id: string;
  target_enabled: boolean;
  alias?: string | null;
  connection_id?: string | null;
  conformance?: string | null;
  deployment_present: boolean;
  deployment_enabled: boolean;
  excluded_reason?: string | null;
};

export type AiEffectiveChainItem = {
  deployment_id: string;
  alias: string;
  connection_id: string;
  upstream_model: string;
  conformance: string;
  enabled: boolean;
};

export type AiEffectiveRouteRow = {
  route: string;
  operation: string;
  tenant_id?: string | null;
  status: AiEffectiveRouteStatus;
  gap?: string | null;
  eligible: AiEffectiveChainItem[];
  configured_targets: AiEffectiveConfiguredTarget[];
  prompt_key?: string | null;
  budget_policy_id?: string | null;
  admission?: string | null;
  route_version: number;
};

export type AiUsageSource = "invocation" | "daily_rollup" | "mixed";

export type AiCostWindow = {
  from_day: string;
  to_day: string;
  invocations: number;
  errors: number;
  error_bps: number;
  cost_micros: number;
  input_tokens: number;
  output_tokens: number;
  media_units: number;
  source: AiUsageSource;
};

export type AiCostWindows = {
  today: AiCostWindow;
  d7: AiCostWindow;
  d30: AiCostWindow;
  mtd: AiCostWindow;
};

export type AiBudgetWindow = {
  tenant_id?: string | null;
  label: string;
  policy_id: string;
  policy_route?: string | null;
  budget_micros: number;
  spent_micros: number;
  reserved_micros: number;
  remaining_micros: number;
  used_bps: number;
  alert_threshold_bps?: number | null;
  /** True only when policy defines a threshold and used_bps meets it. */
  alert_hit: boolean;
};

export type AiOverview = {
  control_plane_version: number;
  connections: number;
  credentials: number;
  deployments: number;
  routes: number;
  prompts: number;
  rate_limit_policies: number;
  budget_policies: number;
  effective_routes: AiEffectiveRouteRow[];
  effective_ready: number;
  effective_blocked: number;
  budget_windows?: AiBudgetWindow[];
  cost_windows?: AiCostWindows;
};

export type AiPresetEndpoint = {
  adapter_id: string;
  endpoint_path: string;
  method: "get" | "post" | "put" | "delete";
  stream_path?: string | null;
};

export type AiRateLimitDefaults = {
  requests_per_minute?: number | null;
  tokens_per_minute?: number | null;
  max_concurrency?: number | null;
};

export type AiProviderPreset = {
  id: string;
  version: number;
  display_name: string;
  auth: string;
  docs_url?: string | null;
  default_base_url?: string | null;
  operation_defaults: Record<string, AiPresetEndpoint>;
  rate_limit_defaults: Record<string, AiRateLimitDefaults>;
  suggested_operations: string[];
};

export type AiConnection = {
  id: string;
  preset_id?: string | null;
  display_name: string;
  base_url: string;
  enabled: boolean;
};

export type AiCredentialHealth = "healthy" | "disabled" | "cooling" | "failed" | "unknown";

export type AiCredentialView = {
  id: string;
  connection_id: string;
  label: string;
  priority: number;
  weight: number;
  enabled: boolean;
  secret_present: boolean;
  health: AiCredentialHealth;
  cooling_until_unix_ms?: number | null;
  last_rate_limit_reason?: string | null;
};

export type AiEndpointBinding = {
  adapter_id: string;
  endpoint_path: string;
  method: "get" | "post" | "put" | "delete";
  stream_path?: string | null;
};

export type AiOperationCapabilities = {
  tools: boolean;
  json_schema: boolean;
  streaming: boolean;
  vision: boolean;
  context_window: number;
  max_output_tokens: number;
  embedding_dimensions?: number | null;
  rerank_max_docs?: number | null;
};

export type AiBillingScheme =
  | {
      tokens: {
        input_per_million: number;
        output_per_million: number;
        cached_input_per_million?: number | null;
      };
    }
  | { per_image: { price_per_image: number } }
  | { per_second: { price_per_second: number } }
  | { per_character: { price_per_character: number } }
  | {
      hybrid: Array<
        | {
            tokens: {
              input_per_million: number;
              output_per_million: number;
            };
          }
        | { per_image: { price_per_image: number } }
        | { per_second: { price_per_second: number } }
        | { per_character: { price_per_character: number } }
      >;
    };

export type AiParameterOverrides = {
  temperature?: number | null;
  max_output_tokens?: number | null;
  extra?: unknown;
};

export type AiModelDeployment = {
  id: string;
  alias: string;
  connection_id: string;
  upstream_model: string;
  operation: string;
  enabled: boolean;
  endpoint: AiEndpointBinding;
  capabilities: AiOperationCapabilities;
  billing: AiBillingScheme;
  default_params?: AiParameterOverrides;
  conformance: string;
};

export type AiRouteRequirements = {
  tools?: boolean;
  json_schema?: boolean;
  streaming?: boolean;
  vision?: boolean;
  allow_contract_first?: boolean;
  min_context_window?: number | null;
  embedding_dimensions?: number | null;
};

export type AiRouteTarget = {
  deployment_id: string;
  enabled: boolean;
  param_overrides?: AiParameterOverrides;
};

export type AiRouteDefinition = {
  key: string;
  owner: string;
  operation: string;
  targets: AiRouteTarget[];
  version: number;
  tenant_id?: string | null;
  prompt_binding?: { prompt_key: string; version?: string | null } | null;
  requirements?: AiRouteRequirements;
  params?: AiParameterOverrides;
  admission?: string | null;
  budget_policy_id?: string | null;
};

export type AiRateLimitPolicy = {
  id: string;
  version: number;
  requests_per_minute?: number | null;
  tokens_per_minute?: number | null;
  max_concurrency?: number | null;
};

export type AiRateLimitPolicyInput = {
  id: string;
  requests_per_minute?: number | null;
  tokens_per_minute?: number | null;
  max_concurrency?: number | null;
  expected_version?: number;
};

export type AiBudgetPolicy = {
  id: string;
  version: number;
  tenant_id?: string | null;
  route?: string | null;
  budget_micros: number;
  alert_threshold_bps?: number | null;
};

export type AiPromptRecord = {
  key: string;
  owner: string;
  active_version?: string | null;
  versions: AiPromptVersion[];
};

export type AiPromptMessage = {
  role: string;
  content: string;
};

export type AiPromptVersion = {
  version_id: string;
  status: string;
  content_hash: string;
  messages: AiPromptMessage[];
};

export type AiInvocationFilter = {
  route?: string;
  tenant_id?: string;
  status?: string;
  from?: string;
  to?: string;
  page?: number;
  pageSize?: number;
};

export type AiUsageFilter = {
  route?: string;
  tenant_id?: string;
  group_by?: "route" | "model" | "provider" | "day";
  from?: string;
  to?: string;
};

export type AiAttemptView = {
  index: number;
  deployment_id: string;
  credential_id?: string | null;
  admission_scope: string;
  admission_decision: string;
  rate_delayed_ms: number;
  status: string;
  error_code?: string | null;
  latency_ms: number;
  outcome_unknown: boolean;
};

export type AiPromptSnapshot = {
  key?: string | null;
  version?: string | null;
  content_hash?: string | null;
};

export type AiInvocationUsage = {
  input_tokens: number;
  output_tokens: number;
  media_units: number;
  cost_micros: number;
};

export type AiInvocationView = {
  id: string;
  request_id: string;
  route: string;
  operation: string;
  control_plane_version: number;
  route_version: number;
  prompt_snapshot?: AiPromptSnapshot | null;
  tenant_id?: string | null;
  status: string;
  error_code?: string | null;
  cost_micros: number;
  finish_reason?: string | null;
  created_at: string;
  created_at_unix_ms: number;
  finished_at_unix_ms?: number | null;
  deployment_id?: string | null;
  latency_ms?: number | null;
  admission_decision?: string | null;
  rate_delayed_ms?: number | null;
  outcome_unknown: boolean;
  attempts: AiAttemptView[];
  usage: AiInvocationUsage;
};

export type AiInvocationListResponse = {
  items: AiInvocationView[];
  total: number;
  page: number;
  pageSize: number;
};

export type AiUsageBucket = {
  bucket?: string | null;
  group_by: string;
  invocations: number;
  input_tokens: number;
  output_tokens: number;
  cost_micros: number;
  media_units: number;
};

export type AiUsageListResponse = {
  items: AiUsageBucket[];
  source: AiUsageSource;
};

export type AiItemsResponse<T> = {
  items: T[];
};

export type AiEgressProbe = {
  ok: boolean;
  skipped: boolean;
  base_url: string;
  code?: string | null;
  reason?: string | null;
};

export type AiProbeStatus = {
  ok: boolean | null;
  skipped: boolean;
  reason?: string | null;
  credential_count?: number | null;
  secrets_present?: number | null;
};

export type AiConnectionTestResponse = {
  authentication: AiProbeStatus;
  egress: AiEgressProbe;
  model_list: AiProbeStatus;
  generation: AiProbeStatus;
};

export type AiResolvedTarget = {
  deployment_id: string;
  alias: string;
  connection_id: string;
  upstream_model: string;
  adapter: string;
  conformance: string;
};

export type AiRouteResolution = {
  control_plane_version: number;
  route_version: number;
  operation: string;
  targets: AiResolvedTarget[];
};

/** Minimum usable gateway: connection → deployment → route (prompts optional). */
export function isConfiguredOverview(overview: AiOverview | null | undefined): boolean {
  if (!overview) return false;
  return overview.connections > 0 && overview.deployments > 0 && overview.routes > 0;
}
