/** Typed UI DTOs for unified AI Admin HTTP (`/admin/ai/*`). */

export type AiOverview = {
  control_plane_version: number;
  connections: number;
  credentials: number;
  deployments: number;
  routes: number;
  prompts: number;
  rate_limit_policies: number;
  budget_policies: number;
};

export type AiConnection = {
  id: string;
  preset_id?: string | null;
  display_name: string;
  base_url: string;
  enabled: boolean;
};

export type AiCredentialView = {
  id: string;
  connection_id: string;
  label: string;
  priority: number;
  weight: number;
  enabled: boolean;
  secret_present: boolean;
  cooling_until?: string | null;
  last_rate_limit_reason?: string | null;
};

export type AiModelDeployment = {
  id: string;
  alias: string;
  connection_id: string;
  upstream_model: string;
  operation: string;
  enabled: boolean;
  endpoint?: Record<string, unknown>;
  capabilities?: Record<string, unknown>;
  billing?: Record<string, unknown>;
  conformance?: string;
};

export type AiRouteDefinition = {
  key: string;
  owner: string;
  operation: string;
  targets: Array<{ deployment_id: string; enabled: boolean }>;
  version: number;
  tenant_id?: string | null;
  prompt_binding?: { prompt_key: string; version?: string | null } | null;
  admission?: string | null;
  budget_policy_id?: string | null;
  requirements?: Record<string, unknown>;
};

export type AiRateLimitPolicy = {
  id: string;
  requests_per_minute?: number | null;
  tokens_per_minute?: number | null;
  max_concurrency?: number | null;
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
  versions?: AiPromptVersion[];
};

export type AiPromptVersion = {
  version_id: string;
  status: string;
  content_hash: string;
  messages?: unknown;
};

export type AiInvocationFilter = {
  route?: string;
  tenant_id?: string;
  operation?: string;
  provider?: string;
  deployment_id?: string;
  status?: string;
  outcome_unknown?: boolean;
  from?: string;
  to?: string;
  limit?: number;
  offset?: number;
  sort?: string;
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
  provider?: string;
  status: string;
  error_code?: string | null;
  latency_ms?: number | null;
  fallback_reason?: string | null;
  /** Redacted operator message — never raw provider headers. */
  error_message?: string | null;
};

export type AiInvocationView = {
  id: string;
  route: string;
  tenant_id?: string | null;
  operation: string;
  provider?: string | null;
  deployment_id?: string | null;
  status: string;
  outcome_unknown?: boolean;
  control_plane_version?: number;
  route_version?: number;
  admission_decision?: string | null;
  rate_delayed_ms?: number | null;
  created_at?: string;
  attempts?: AiAttemptView[];
  /** Invocation-level usage only — do not sum attempt usage on top. */
  usage?: {
    input_tokens?: number;
    output_tokens?: number;
    cost_micros?: number;
  };
};

export type AiUsageBucket = {
  key?: string;
  group?: string;
  bucket?: string | null;
  day?: string;
  route?: string;
  model?: string;
  provider?: string;
  deployment_id?: string;
  invocations?: number;
  input_tokens?: number;
  output_tokens?: number;
  cost_micros?: number;
  media_units?: number;
};

export type AiListEnvelope<T> = {
  items: T[];
};

export function isConfiguredOverview(overview: AiOverview | null | undefined): boolean {
  if (!overview) return false;
  return (
    overview.connections > 0 ||
    overview.deployments > 0 ||
    overview.routes > 0
  );
}
