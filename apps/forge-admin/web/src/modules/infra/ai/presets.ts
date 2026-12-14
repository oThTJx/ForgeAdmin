/** Operation / billing helpers. Provider catalogs come from `GET /admin/ai/presets`. */

import type {
  AiBillingScheme,
  AiOperationCapabilities,
  AiProviderPreset,
  AiSuggestedModel,
} from "./types";

export type AiPresetDraft = {
  id: string;
  display_name: string;
  auth: string;
  docs_url?: string | null;
  default_base_url: string;
  rate_limit_defaults: {
    requests_per_minute?: number;
    tokens_per_minute?: number;
    max_concurrency?: number;
  };
  /** Operations this provider commonly supports — drafts only, never auto-enabled. */
  suggested_operations: string[];
  suggested_models: AiSuggestedModel[];
  operation_defaults?: AiProviderPreset["operation_defaults"];
  capability_defaults?: Record<string, AiOperationCapabilities>;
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

export function toPresetDraft(preset: AiProviderPreset): AiPresetDraft {
  const chatLimits = preset.rate_limit_defaults?.chat ?? {};
  return {
    id: preset.id,
    display_name: preset.display_name,
    auth: preset.auth ?? "bearer",
    docs_url: preset.docs_url ?? null,
    default_base_url: preset.default_base_url ?? "",
    rate_limit_defaults: {
      requests_per_minute: chatLimits.requests_per_minute ?? undefined,
      tokens_per_minute: chatLimits.tokens_per_minute ?? undefined,
      max_concurrency: chatLimits.max_concurrency ?? undefined,
    },
    suggested_operations: (
      preset.suggested_operations ?? Object.keys(preset.operation_defaults ?? {})
    ).filter((op) => (SUPPORTED_OPERATIONS as readonly string[]).includes(op)),
    suggested_models: preset.suggested_models ?? [],
    operation_defaults: preset.operation_defaults,
    capability_defaults: preset.capability_defaults,
  };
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

export function slugifyId(raw: string): string {
  return (
    raw
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "_")
      .replace(/^_+|_+$/g, "")
      .slice(0, 48) || "item"
  );
}

/** Stable connection id from display name; never operator-typed. */
export function nextConnectionId(
  displayName: string,
  existingIds: ReadonlySet<string>,
  seed = "connection",
): string {
  const base = slugifyId(displayName) || slugifyId(seed);
  if (!existingIds.has(base)) return base;
  let n = 2;
  while (existingIds.has(`${base}_${n}`)) n += 1;
  return `${base}_${n}`;
}

/** Stable deployment id from connection + operation + upstream model. */
export function nextDeploymentId(
  connectionId: string,
  operation: string,
  upstreamModel: string,
  existingIds: ReadonlySet<string>,
): string {
  const modelPart = slugifyId(upstreamModel) || "model";
  const base = `${slugifyId(connectionId)}_${slugifyId(operation)}_${modelPart}`;
  if (!existingIds.has(base)) return base;
  let n = 2;
  while (existingIds.has(`${base}_${n}`)) n += 1;
  return `${base}_${n}`;
}

/** Stable prompt key from display name; never operator-typed. */
export function nextPromptKey(
  displayName: string,
  existingKeys: ReadonlySet<string>,
  seed = "prompt",
): string {
  const base = slugifyId(displayName) || slugifyId(seed);
  if (!existingKeys.has(base)) return base;
  let n = 2;
  while (existingKeys.has(`${base}_${n}`)) n += 1;
  return `${base}_${n}`;
}

export function modelsForOperation(
  preset: AiPresetDraft | null | undefined,
  operation: string,
): AiSuggestedModel[] {
  if (!preset) return [];
  return preset.suggested_models.filter((model) => model.operation === operation);
}

/** Merge curated catalog with live `/models` ids (catalog pricing wins on id match). */
export function mergeCatalogWithLive(
  catalog: AiSuggestedModel[],
  liveIds: string[],
  operation: string,
): AiSuggestedModel[] {
  const byId = new Map<string, AiSuggestedModel>();
  for (const model of catalog) {
    if (model.operation !== operation) continue;
    byId.set(model.upstream_model, model);
  }
  for (const id of liveIds) {
    const trimmed = id.trim();
    if (!trimmed || byId.has(trimmed)) continue;
    byId.set(trimmed, { upstream_model: trimmed, operation });
  }
  return [...byId.values()].sort((a, b) =>
    a.upstream_model.localeCompare(b.upstream_model),
  );
}

/** Prefer server preset endpoint; fall back to local operation defaults. */
export function resolveEndpointForOperation(
  operation: string,
  preset?: AiPresetDraft | AiProviderPreset | null,
): { adapter_id: string; endpoint_path: string } {
  const fromPreset = preset?.operation_defaults?.[operation];
  if (fromPreset?.adapter_id && fromPreset.endpoint_path) {
    return {
      adapter_id: fromPreset.adapter_id,
      endpoint_path: fromPreset.endpoint_path,
    };
  }
  return defaultEndpoint(operation);
}

/** Media / custom-only operations stay Config/Conformance — never Ready. */
export const PRESET_ONLY_OPERATIONS = new Set([
  "image_generation",
  "image_edit",
  "video_generation",
  "realtime",
]);

export type BillingKind =
  | "tokens"
  | "per_image"
  | "per_second"
  | "per_character"
  | "hybrid";

/** Host-registered provider adapters (keep in sync with forge-model-providers). */
export const REGISTERED_ADAPTERS = [
  "openai_chat",
  "openai_responses",
  "anthropic_messages",
  "openai_embeddings",
  "openai_rerank",
  "translation",
  "openai_media",
  "openai_realtime",
] as const;

export type RegisteredAdapter = (typeof REGISTERED_ADAPTERS)[number];

/** Adapters that make sense for an Operation; always appends a saved unknown value. */
export function adaptersForOperation(
  operation: string,
  current?: string | null,
): string[] {
  const recommended: string[] = (() => {
    switch (operation) {
      case "embedding":
        return ["openai_embeddings"];
      case "rerank":
        return ["openai_rerank"];
      case "translation":
        return ["translation"];
      case "image_generation":
      case "image_edit":
      case "speech_to_text":
      case "text_to_speech":
      case "video_generation":
        return ["openai_media"];
      case "realtime":
        return ["openai_realtime"];
      case "chat":
      default:
        return ["openai_chat", "openai_responses", "anthropic_messages"];
    }
  })();
  const trimmed = current?.trim();
  if (trimmed && !recommended.includes(trimmed)) {
    recommended.push(trimmed);
  }
  return recommended;
}

/** Default path when the operator picks an adapter (media still follows Operation). */
export function endpointPathForAdapter(
  adapterId: string,
  operation?: string,
): string {
  switch (adapterId) {
    case "openai_responses":
      return "/responses";
    case "anthropic_messages":
      return "/v1/messages";
    case "openai_embeddings":
      return "/embeddings";
    case "openai_rerank":
      return "/rerank";
    case "translation":
      return "/v1/translate";
    case "openai_realtime":
      return "/realtime";
    case "openai_media":
      return defaultEndpoint(operation ?? "image_generation").endpoint_path;
    case "openai_chat":
    default:
      return "/chat/completions";
  }
}

/** Default adapter + path for Admin drafts (matches registered providers). */
export function defaultEndpoint(operation: string): {
  adapter_id: string;
  endpoint_path: string;
} {
  switch (operation) {
    case "embedding":
      return { adapter_id: "openai_embeddings", endpoint_path: "/embeddings" };
    case "rerank":
      return { adapter_id: "openai_rerank", endpoint_path: "/rerank" };
    case "translation":
      return { adapter_id: "translation", endpoint_path: "/v1/translate" };
    case "image_generation":
      return { adapter_id: "openai_media", endpoint_path: "/images/generations" };
    case "speech_to_text":
      return { adapter_id: "openai_media", endpoint_path: "/audio/transcriptions" };
    case "text_to_speech":
      return { adapter_id: "openai_media", endpoint_path: "/audio/speech" };
    case "video_generation":
      return { adapter_id: "openai_media", endpoint_path: "/videos" };
    default:
      return { adapter_id: "openai_chat", endpoint_path: "/chat/completions" };
  }
}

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
      return {
        per_character: { price_per_character: values.price_per_character ?? 0 },
      };
    case "hybrid": {
      const parts: Record<string, unknown>[] = [];
      if (
        values.input_per_million != null ||
        values.output_per_million != null
      ) {
        parts.push({
          tokens: {
            input_per_million: values.input_per_million ?? 0,
            output_per_million: values.output_per_million ?? 0,
          },
        });
      }
      if (values.price_per_image != null) {
        parts.push({ per_image: { price_per_image: values.price_per_image } });
      }
      if (values.price_per_second != null) {
        parts.push({ per_second: { price_per_second: values.price_per_second } });
      }
      if (values.price_per_character != null) {
        parts.push({
          per_character: { price_per_character: values.price_per_character },
        });
      }
      if (parts.length === 0) {
        parts.push({
          tokens: { input_per_million: 0, output_per_million: 0 },
        });
      }
      return { hybrid: parts };
    }
  }
}

export type BillingFormValues = {
  billing_kind: BillingKind;
  input_per_million?: number;
  output_per_million?: number;
  price_per_image?: number;
  price_per_second?: number;
  price_per_character?: number;
};

/** Decode a stored billing scheme into Admin form fields (edit must not reset it). */
export function decodeBilling(scheme?: AiBillingScheme | null): BillingFormValues {
  const empty: BillingFormValues = { billing_kind: "tokens" };
  if (!scheme) return empty;
  if ("tokens" in scheme) {
    return {
      billing_kind: "tokens",
      input_per_million: scheme.tokens.input_per_million,
      output_per_million: scheme.tokens.output_per_million,
    };
  }
  if ("per_image" in scheme) {
    return { billing_kind: "per_image", price_per_image: scheme.per_image.price_per_image };
  }
  if ("per_second" in scheme) {
    return {
      billing_kind: "per_second",
      price_per_second: scheme.per_second.price_per_second,
    };
  }
  if ("per_character" in scheme) {
    return {
      billing_kind: "per_character",
      price_per_character: scheme.per_character.price_per_character,
    };
  }
  const decoded: BillingFormValues = { billing_kind: "hybrid" };
  for (const part of scheme.hybrid) {
    if ("tokens" in part) {
      decoded.input_per_million = part.tokens.input_per_million;
      decoded.output_per_million = part.tokens.output_per_million;
    } else if ("per_image" in part) {
      decoded.price_per_image = part.per_image.price_per_image;
    } else if ("per_second" in part) {
      decoded.price_per_second = part.per_second.price_per_second;
    } else if ("per_character" in part) {
      decoded.price_per_character = part.per_character.price_per_character;
    }
  }
  return decoded;
}

/** Billing units that can settle for an operation; hybrid mixes several. */
export function billingKindsForOperation(operation: string): BillingKind[] {
  switch (operation) {
    case "embedding":
    case "rerank":
    case "chat":
      return ["tokens", "hybrid"];
    case "translation":
      return ["per_character", "tokens", "hybrid"];
    case "text_to_speech":
      return ["per_character", "hybrid"];
    case "image_generation":
    case "image_edit":
      return ["per_image", "hybrid"];
    case "speech_to_text":
    case "video_generation":
    case "realtime":
      return ["per_second", "hybrid"];
    default:
      return ["tokens", "per_image", "per_second", "per_character", "hybrid"];
  }
}

const CAPABILITY_FIELDS: Record<string, Array<keyof AiOperationCapabilities>> = {
  chat: [
    "tools",
    "json_schema",
    "streaming",
    "vision",
    "context_window",
    "max_output_tokens",
  ],
  embedding: ["embedding_dimensions"],
  rerank: ["rerank_max_docs"],
};

export function capabilityFieldsForOperation(
  operation: string,
): Array<keyof AiOperationCapabilities> {
  return CAPABILITY_FIELDS[operation] ?? [];
}

/** Preset capability defaults merged with safe operation defaults. */
export function defaultCapabilities(
  operation: string,
  preset?: AiPresetDraft | null,
): AiOperationCapabilities {
  const base: AiOperationCapabilities = {
    tools: false,
    json_schema: false,
    streaming: false,
    vision: false,
    context_window: 0,
    max_output_tokens: 0,
    embedding_dimensions: null,
    rerank_max_docs: null,
  };
  if (operation === "chat") {
    base.tools = true;
    base.json_schema = true;
    base.streaming = true;
    base.context_window = 128000;
    base.max_output_tokens = 8192;
  } else if (operation === "rerank") {
    base.rerank_max_docs = 100;
  }
  const fromPreset = preset?.capability_defaults?.[operation];
  return fromPreset ? { ...base, ...fromPreset } : base;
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
