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

export type AiBudgetWindowName = "day" | "month";

export type AiBudgetState = "active" | "disabled";

export type AiBudgetStatus = {
  policy_id: string;
  name: string;
  tenant_id?: string | null;
  route?: string | null;
  budget_window: AiBudgetWindowName;
  window_start_unix_ms: number;
  window_end_unix_ms: number;
  status: AiBudgetState;
  hard_stop: boolean;
  limit_micros: number;
  spent_micros: number;
  reserved_micros: number;
  remaining_micros: number;
  used_bps: number;
  burn_rate_micros_per_hour?: number | null;
  projected_micros?: number | null;
  thresholds_crossed_bps: number[];
};

export type AiBudgetAlert = {
  policy_id: string;
  policy_name: string;
  tenant_id?: string | null;
  route?: string | null;
  window_start_unix_ms: number;
  threshold_bps: number;
  spent_micros: number;
  created_at_unix_ms: number;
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
  budget_windows?: AiBudgetStatus[];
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

/** Curated catalog row for Admin searchable seed/autocomplete (not a live `/models` probe). */
export type AiSuggestedModel = {
  upstream_model: string;
  operation: string;
  label?: string | null;
  input_per_million?: number | null;
  output_per_million?: number | null;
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
  /** Preset capability defaults per operation (tools, vision, context window, …). */
  capability_defaults?: Record<string, AiOperationCapabilities>;
  suggested_operations: string[];
  suggested_models?: AiSuggestedModel[];
};

export type AiConnection = {
  id: string;
  preset_id?: string | null;
  display_name: string;
  base_url: string;
  enabled: boolean;
  version?: number;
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

export type AiReasoningConfig = {
  enabled: boolean;
  effort?: "low" | "medium" | "high";
  budget_tokens?: number;
};

export type AiParameterOverrides = {
  temperature?: number | null;
  top_p?: number | null;
  seed?: number | null;
  max_output_tokens?: number | null;
  stop?: string[];
  reasoning?: AiReasoningConfig | string | Record<string, unknown> | null;
  extra?: unknown;
};

export type AiModelDeployment = {
  id: string;
  version?: number;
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
  /** Operator-facing title; key remains the durable id. */
  display_name: string;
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
  name: string;
  tenant_id?: string | null;
  route?: string | null;
  budget_window: AiBudgetWindowName;
  limit_micros: number;
  hard_stop: boolean;
  alert_thresholds_bps: number[];
  status: AiBudgetState;
  description?: string | null;
  created_at_unix_ms?: number;
  updated_at_unix_ms?: number;
  expected_version?: number;
};

export type AiPromptRecord = {
  key: string;
  /** Operator-facing title; key remains the durable id. */
  display_name: string;
  active_version?: string | null;
  /** Declared template variables for this prompt. */
  variables?: AiPromptVariable[];
  versions: AiPromptVersion[];
};

export type AiPromptVariable = {
  name: string;
  required: boolean;
  default?: string | null;
  var_type?: string;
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
  operation?: string;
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
  errors?: number;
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

export type AiDiscoveredModel = {
  id: string;
};

export type AiDiscoverModelsResponse = {
  connection_id: string;
  credential_id: string;
  auth: string;
  items: AiDiscoveredModel[];
};

/** Minimum usable gateway: connection → deployment → route (prompts optional). */
export function isConfiguredOverview(overview: AiOverview | null | undefined): boolean {
  if (!overview) return false;
  return overview.connections > 0 && overview.deployments > 0 && overview.routes > 0;
}
