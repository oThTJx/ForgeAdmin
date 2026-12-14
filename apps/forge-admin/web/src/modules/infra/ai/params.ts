/** Encode/decode control-plane ParameterOverrides for Admin forms. */

import type { AiParameterOverrides, AiReasoningConfig } from "./types";

export const RESERVED_PARAM_EXTRA_KEYS = [
  "model",
  "messages",
  "input",
  "prompt",
  "stream",
  "tools",
  "response_format",
  "system",
  "temperature",
  "top_p",
  "seed",
  "stop",
  "max_tokens",
  "max_completion_tokens",
  "max_output_tokens",
  "reasoning",
  "reasoning_effort",
  "thinking",
  "enable_thinking",
  "authorization",
  "api_key",
  "x-api-key",
] as const;

/** Route overrides need tri-state thinking; deployment defaults use on/off only. */
export type ThinkingMode = "inherit" | "on" | "off";

export type AiParamFormValues = {
  temperature?: number | null;
  top_p?: number | null;
  seed?: number | null;
  stop?: string[] | null;
  max_output_tokens?: number | null;
  /** Prefer this over boolean for Admin forms (inherit / on / off). */
  thinking_mode?: ThinkingMode | null;
  thinking_enabled?: boolean | null;
  thinking_effort?: "low" | "medium" | "high" | null;
  extra_json?: string | null;
};

export function thinkingModeFromEnabled(
  enabled: boolean | null | undefined,
): ThinkingMode {
  if (enabled === true) return "on";
  if (enabled === false) return "off";
  return "inherit";
}

export function thinkingEnabledFromMode(
  mode: ThinkingMode | null | undefined,
): boolean | undefined {
  if (mode === "on") return true;
  if (mode === "off") return false;
  return undefined;
}

export function parseExtraJson(
  text: string | null | undefined,
): { ok: true; value?: Record<string, unknown> } | { ok: false; error: string } {
  const trimmed = (text ?? "").trim();
  if (!trimmed) return { ok: true, value: undefined };
  try {
    const parsed = JSON.parse(trimmed) as unknown;
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
      return { ok: false, error: "extra_must_be_object" };
    }
    const obj = parsed as Record<string, unknown>;
    for (const key of RESERVED_PARAM_EXTRA_KEYS) {
      if (Object.prototype.hasOwnProperty.call(obj, key)) {
        return { ok: false, error: "extra_reserved_key" };
      }
    }
    return { ok: true, value: obj };
  } catch {
    return { ok: false, error: "extra_invalid_json" };
  }
}

function normalizeReasoning(
  raw: AiParameterOverrides["reasoning"],
): AiReasoningConfig | undefined {
  if (raw == null) return undefined;
  if (typeof raw === "string") {
    const effort = raw as AiReasoningConfig["effort"];
    return { enabled: true, effort };
  }
  if (typeof raw === "object" && !Array.isArray(raw)) {
    const obj = raw as Record<string, unknown>;
    if (typeof obj.enabled === "boolean") {
      const config: AiReasoningConfig = { enabled: obj.enabled };
      if (obj.effort === "low" || obj.effort === "medium" || obj.effort === "high") {
        config.effort = obj.effort;
      }
      if (typeof obj.budget_tokens === "number") {
        config.budget_tokens = obj.budget_tokens;
      }
      return config;
    }
  }
  return undefined;
}

export function decodeParamForm(
  params?: AiParameterOverrides | null,
): AiParamFormValues {
  const reasoning = normalizeReasoning(params?.reasoning);
  let extra_json = "";
  if (params?.extra != null) {
    try {
      extra_json = JSON.stringify(params.extra, null, 2);
    } catch {
      extra_json = "";
    }
  }
  const thinking_enabled = reasoning?.enabled;
  return {
    temperature: params?.temperature ?? undefined,
    top_p: params?.top_p ?? undefined,
    seed: params?.seed ?? undefined,
    stop: params?.stop?.length ? params.stop : undefined,
    max_output_tokens: params?.max_output_tokens ?? undefined,
    thinking_mode: thinkingModeFromEnabled(thinking_enabled),
    thinking_enabled,
    thinking_effort: reasoning?.effort ?? undefined,
    extra_json: extra_json || undefined,
  };
}

export function encodeParamForm(
  values: AiParamFormValues,
): AiParameterOverrides | undefined {
  const out: AiParameterOverrides = {};
  if (values.temperature != null && !Number.isNaN(Number(values.temperature))) {
    out.temperature = Number(values.temperature);
  }
  if (values.top_p != null && !Number.isNaN(Number(values.top_p))) {
    out.top_p = Number(values.top_p);
  }
  if (values.seed != null && !Number.isNaN(Number(values.seed))) {
    out.seed = Math.trunc(Number(values.seed));
  }
  const stop = (values.stop ?? [])
    .map((entry) => entry.trim())
    .filter((entry) => entry.length > 0);
  if (stop.length > 0) {
    out.stop = stop;
  }
  if (
    values.max_output_tokens != null &&
    !Number.isNaN(Number(values.max_output_tokens))
  ) {
    out.max_output_tokens = Number(values.max_output_tokens);
  }
  const thinkingEnabled =
    values.thinking_mode != null && values.thinking_mode !== undefined
      ? thinkingEnabledFromMode(values.thinking_mode)
      : values.thinking_enabled === true || values.thinking_enabled === false
        ? values.thinking_enabled
        : undefined;
  if (thinkingEnabled === true || thinkingEnabled === false) {
    const reasoning: AiReasoningConfig = { enabled: thinkingEnabled };
    if (thinkingEnabled && values.thinking_effort) {
      reasoning.effort = values.thinking_effort;
    }
    out.reasoning = reasoning;
  }
  const extra = parseExtraJson(values.extra_json);
  if (!extra.ok) {
    throw new Error(extra.error);
  }
  if (extra.value) {
    out.extra = extra.value;
  }
  if (
    out.temperature === undefined &&
    out.top_p === undefined &&
    out.seed === undefined &&
    out.stop === undefined &&
    out.max_output_tokens === undefined &&
    out.reasoning === undefined &&
    out.extra === undefined
  ) {
    return undefined;
  }
  return out;
}

/** Operations that accept chat-shaped sampling parameters on the control plane. */
export function supportsChatParams(operation: string | undefined | null): boolean {
  return operation === "chat" || operation === "translation";
}

export function supportsThinking(operation: string | undefined | null): boolean {
  return operation === "chat";
}
