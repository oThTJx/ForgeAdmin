/** Client-side Provider Preset drafts for quick-connect (no server round-trip). */

export type AiPresetDraft = {
  id: string;
  display_name: string;
  default_base_url: string;
  rate_limit_defaults: {
    requests_per_minute?: number;
    tokens_per_minute?: number;
    max_concurrency?: number;
  };
  /** Operations this preset commonly supports — drafts only, never auto-enabled. */
  suggested_operations: string[];
};

export const AI_PRESETS: AiPresetDraft[] = [
  {
    id: "openai",
    display_name: "OpenAI",
    default_base_url: "https://api.openai.com/v1",
    rate_limit_defaults: {
      requests_per_minute: 60,
      tokens_per_minute: 100_000,
      max_concurrency: 8,
    },
    suggested_operations: ["chat", "embedding"],
  },
  {
    id: "anthropic",
    display_name: "Anthropic",
    default_base_url: "https://api.anthropic.com",
    rate_limit_defaults: {
      requests_per_minute: 50,
      tokens_per_minute: 80_000,
      max_concurrency: 4,
    },
    suggested_operations: ["chat"],
  },
  {
    id: "custom_openai_compatible",
    display_name: "Custom OpenAI-compatible",
    default_base_url: "",
    rate_limit_defaults: {
      requests_per_minute: 60,
      max_concurrency: 4,
    },
    suggested_operations: ["chat"],
  },
];

export function connectionDraftFromPreset(preset: AiPresetDraft): {
  id: string;
  preset_id: string;
  display_name: string;
  base_url: string;
  enabled: boolean;
} {
  return {
    id: preset.id,
    preset_id: preset.id,
    display_name: preset.display_name,
    base_url: preset.default_base_url,
    enabled: true,
  };
}

export const SUPPORTED_OPERATIONS = [
  "chat",
  "embedding",
  "rerank",
  "translation",
  "image_generation",
  "speech_to_text",
  "text_to_speech",
] as const;

export type SupportedOperation = (typeof SUPPORTED_OPERATIONS)[number];

/** Media / custom-only operations stay Config/Conformance — never Ready. */
export const PRESET_ONLY_OPERATIONS = new Set([
  "image_generation",
  "image_edit",
  "video_generation",
  "realtime",
]);

export type BillingKind = "tokens" | "per_image" | "per_second" | "per_character" | "hybrid";

export function billingPayload(
  kind: BillingKind,
  values: {
    input_per_million?: number;
    output_per_million?: number;
    price_per_image?: number;
    price_per_second?: number;
    price_per_character?: number;
  },
): Record<string, unknown> {
  switch (kind) {
    case "tokens":
      return {
        tokens: {
          input_per_million: values.input_per_million ?? 0,
          output_per_million: values.output_per_million ?? 0,
        },
      };
    case "per_image":
      return { per_image: { price_per_image: values.price_per_image ?? 0 } };
    case "per_second":
      return { per_second: { price_per_second: values.price_per_second ?? 0 } };
    case "per_character":
      return { per_character: { price_per_character: values.price_per_character ?? 0 } };
    case "hybrid":
      return {
        hybrid: [
          {
            tokens: {
              input_per_million: values.input_per_million ?? 0,
              output_per_million: values.output_per_million ?? 0,
            },
          },
        ],
      };
  }
}

export type DeploymentStatus = "ready" | "config" | "conformance" | "unknown";

/** UI status for a deployment; preset-only/media never become Ready. */
export function deploymentStatus(
  operation: string,
  conformance: string,
): DeploymentStatus {
  if (PRESET_ONLY_OPERATIONS.has(operation)) {
    return conformance === "failed" ? "conformance" : "config";
  }
  if (conformance === "passed") return "ready";
  if (conformance === "failed") return "conformance";
  return conformance === "contract_first" ? "config" : "unknown";
}

/** Switching Operation on an existing Deployment creates a new id — never an Operation map. */
export function resolveDeploymentSaveId(
  editingId: string | null,
  formId: string,
  nextOperation: string,
  previousOperation?: string,
): string {
  if (editingId && previousOperation && nextOperation !== previousOperation) {
    return `${formId}_${nextOperation}`;
  }
  return formId;
}

/** Discovery only produces disabled drafts — never enables models. */
export function discoveryDraftsFromPreset(
  connectionId: string,
  operations: string[],
): Array<{
  id: string;
  alias: string;
  connection_id: string;
  upstream_model: string;
  operation: string;
  enabled: boolean;
  conformance: string;
}> {
  return operations.map((operation) => ({
    id: `${connectionId}_${operation}_draft`,
    alias: `${connectionId}-${operation}`,
    connection_id: connectionId,
    upstream_model: "",
    operation,
    enabled: false,
    conformance: PRESET_ONLY_OPERATIONS.has(operation) ? "contract_first" : "unknown",
  }));
}
