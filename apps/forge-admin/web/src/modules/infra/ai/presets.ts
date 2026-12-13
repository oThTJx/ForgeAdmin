/** Operation / billing helpers. Provider presets come from `GET /admin/ai/presets`. */

import type {
  AiBillingScheme,
  AiModelDeployment,
  AiOperationCapabilities,
  AiPresetEndpoint,
  AiProviderPreset,
} from "./types";

export type AiPresetDraft = {
  id: string;
  version: number;
  display_name: string;
  auth: string;
  docs_url?: string;
  default_base_url: string;
  rate_limit_defaults: {
    requests_per_minute?: number;
    tokens_per_minute?: number;
    max_concurrency?: number;
  };
  /** Operations this preset commonly supports — drafts only, never auto-enabled. */
  suggested_operations: string[];
  operation_defaults: Record<string, AiPresetEndpoint>;
};

/** Operations offered in the Models form. Video stays backend-only until poll settle lands. */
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

export function toSupportedOperation(value: string): SupportedOperation {
  return SUPPORTED_OPERATIONS.find((operation) => operation === value) ?? "chat";
}

export function toPresetDraft(preset: AiProviderPreset): AiPresetDraft {
  const chatLimits = preset.rate_limit_defaults.chat ?? {};
  return {
    id: preset.id,
    version: preset.version,
    display_name: preset.display_name,
    auth: preset.auth,
    docs_url: preset.docs_url ?? undefined,
    default_base_url: preset.default_base_url ?? "",
    rate_limit_defaults: {
      requests_per_minute: chatLimits.requests_per_minute ?? undefined,
      tokens_per_minute: chatLimits.tokens_per_minute ?? undefined,
      max_concurrency: chatLimits.max_concurrency ?? undefined,
    },
    suggested_operations: preset.suggested_operations.filter((operation) =>
      (SUPPORTED_OPERATIONS as readonly string[]).includes(operation),
    ),
    operation_defaults: preset.operation_defaults,
  };
}

function slugifyConnectionId(value: string): string {
  return value
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .slice(0, 48);
}

/** Stable readable id; append a short suffix only when the base is already used. */
export function nextConnectionId(
  raw: string,
  existingIds: ReadonlySet<string>,
  fallback = "connection",
): string {
  const base =
    slugifyConnectionId(raw) ||
    slugifyConnectionId(fallback) ||
    "connection";
  if (!existingIds.has(base)) return base;
  for (let index = 2; index < 100; index += 1) {
    const candidate = `${base}_${index}`;
    if (!existingIds.has(candidate)) return candidate;
  }
  const suffix = crypto.randomUUID().replaceAll("-", "").slice(0, 8);
  return `${base}_${suffix}`;
}

export function connectionDraftFromPreset(preset: AiPresetDraft): {
  preset_id: string;
  display_name: string;
  base_url: string;
} {
  return {
    preset_id: preset.id,
    display_name: preset.display_name,
    base_url: preset.default_base_url,
  };
}

/** Endpoint defaults are server-owned; never duplicate the preset catalog in the UI. */
export function resolveEndpointForOperation(
  operation: string,
  preset?: AiPresetDraft | AiProviderPreset | null,
): AiPresetEndpoint | null {
  const endpoint = preset?.operation_defaults?.[operation];
  if (!endpoint?.adapter_id || !endpoint.endpoint_path) {
    return null;
  }
  return endpoint;
}

/** Media / custom-only operations stay Config/Conformance — never Ready. */
export const PRESET_ONLY_OPERATIONS = new Set([
  "image_generation",
  "image_edit",
  "video_generation",
  "realtime",
]);

export type BillingKind = "tokens" | "per_image" | "per_second" | "per_character" | "hybrid";

/** Suggested billing scheme when creating / switching Operation. */
export function defaultBillingKind(operation: string): BillingKind {
  switch (operation) {
    case "translation":
      return "per_character";
    case "image_generation":
      return "per_image";
    case "video_generation":
    case "speech_to_text":
      return "per_second";
    case "text_to_speech":
      return "per_character";
    default:
      return "tokens";
  }
}

export function billingKindOf(billing: AiBillingScheme): BillingKind {
  if ("tokens" in billing) return "tokens";
  if ("per_image" in billing) return "per_image";
  if ("per_second" in billing) return "per_second";
  if ("per_character" in billing) return "per_character";
  return "hybrid";
}

export function billingValues(billing: AiBillingScheme): {
  input_per_million?: number;
  output_per_million?: number;
  price_per_image?: number;
  price_per_second?: number;
  price_per_character?: number;
} {
  if ("tokens" in billing) {
    return {
      input_per_million: billing.tokens.input_per_million,
      output_per_million: billing.tokens.output_per_million,
    };
  }
  if ("per_image" in billing) {
    return { price_per_image: billing.per_image.price_per_image };
  }
  if ("per_second" in billing) {
    return { price_per_second: billing.per_second.price_per_second };
  }
  if ("per_character" in billing) {
    return { price_per_character: billing.per_character.price_per_character };
  }
  const tokens = billing.hybrid.find((component) => "tokens" in component);
  return tokens && "tokens" in tokens
    ? {
        input_per_million: tokens.tokens.input_per_million,
        output_per_million: tokens.tokens.output_per_million,
      }
    : {};
}

export function billingPayload(
  kind: BillingKind,
  values: {
    input_per_million?: number;
    output_per_million?: number;
    price_per_image?: number;
    price_per_second?: number;
    price_per_character?: number;
  },
): AiBillingScheme {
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

export function defaultCapabilities(operation: string): AiOperationCapabilities {
  const chat = operation === "chat";
  return {
    tools: chat,
    json_schema: chat,
    streaming: chat,
    vision: false,
    context_window: chat ? 128_000 : 0,
    max_output_tokens: chat ? 8_192 : 0,
  };
}

export type DeploymentStatus = "ready" | "config" | "conformance" | "unknown";

/**
 * UI status for a deployment.
 * Preset-only/media: `passed` is routable (Ready); otherwise Config / Conformance.
 */
export function deploymentStatus(
  operation: string,
  conformance: string,
): DeploymentStatus {
  if (conformance === "passed") return "ready";
  if (conformance === "failed") return "conformance";
  if (PRESET_ONLY_OPERATIONS.has(operation) || conformance === "contract_first") {
    return "config";
  }
  return "unknown";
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
): Array<Pick<
  AiModelDeployment,
  "id" | "alias" | "connection_id" | "upstream_model" | "operation" | "enabled" | "conformance"
>> {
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
