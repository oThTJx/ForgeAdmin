export type AiProviderRow = {
  name: string;
  base_url: string;
  api_key_env: string;
  gateway_url?: string | null;
  api_key_configured?: boolean;
  vault_key?: string;
};

export type AiModelRow = {
  id: string;
  provider: string;
  tools: boolean;
  json_schema: boolean;
  vision: boolean;
  streaming: boolean;
  context_window: number;
  cost_per_1k_input: number;
  cost_per_1k_output: number;
};

export type AiLimits = {
  max_cost_per_run_micros: number;
  max_tokens_per_call: number;
};

export type AiPolicy = {
  source: "profile" | "overlay" | string;
  enabled: boolean;
  default: string | null;
  gateway_url?: string | null;
  limits?: AiLimits | null;
  purposes: Record<string, string>;
  fallback: Record<string, string[]>;
  models: AiModelRow[];
  providers: AiProviderRow[];
  purposes_catalog: string[];
};

export type AiResolveResult = {
  ok: boolean;
  purpose: string;
  model?: string;
  provider?: string;
  error?: string;
  capabilities?: {
    tools: boolean;
    json_schema: boolean;
    vision: boolean;
    streaming: boolean;
  };
};

export const PURPOSE_ORDER = [
  "chat",
  "tool_use",
  "summarize",
  "embed",
  "rerank",
  "extract",
  "judge",
] as const;
