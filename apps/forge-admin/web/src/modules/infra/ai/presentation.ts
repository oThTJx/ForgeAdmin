export type AiStatusTone = "success" | "info" | "warning" | "danger" | "neutral";

export type AiStatusPresentation = {
  tone: AiStatusTone;
  labelKey: string;
};

const KNOWN_OPERATIONS = new Set([
  "chat",
  "embedding",
  "rerank",
  "translation",
  "image_generation",
  "image_edit",
  "speech_to_text",
  "text_to_speech",
  "video_generation",
  "realtime",
]);

export function operationLabelKey(operation: string): string {
  return KNOWN_OPERATIONS.has(operation)
    ? `ai.operationLabel.${operation}`
    : "ai.operationLabel.other";
}

const AUTH_SCHEME_LABEL_KEYS: Record<string, string> = {
  bearer: "ai.authScheme.bearer",
  api_key_header: "ai.authScheme.apiKeyHeader",
  anthropic_api_key: "ai.authScheme.anthropicApiKey",
  azure_api_key: "ai.authScheme.azureApiKey",
};

export function authSchemeLabelKey(scheme: string): string {
  return AUTH_SCHEME_LABEL_KEYS[scheme] ?? "ai.authScheme.unknown";
}

export function statusPresentation(status: string): AiStatusPresentation {
  const normalized = status.trim().toLowerCase().replaceAll("-", "_").replaceAll(" ", "_");
  switch (normalized) {
    case "ready":
    case "ok":
    case "succeeded":
    case "success":
    case "completed":
    case "healthy":
    case "enabled":
      return { tone: "success", labelKey: "ai.statusLabel.ready" };
    case "running":
    case "in_flight":
    case "attempting":
    case "pending":
      return { tone: "info", labelKey: "ai.statusLabel.running" };
    case "awaiting_approval":
    case "awaiting_tools":
    case "awaiting_model":
      return { tone: "info", labelKey: "ai.statusLabel.waiting" };
    case "config":
    case "config_only":
      return { tone: "warning", labelKey: "ai.statusLabel.config" };
    case "contract_first":
      return { tone: "info", labelKey: "ai.statusLabel.contractFirst" };
    case "conformance":
    case "conformance_required":
      return { tone: "warning", labelKey: "ai.statusLabel.needsConformance" };
    case "outcome_unknown":
    case "unknown_outcome":
      return { tone: "warning", labelKey: "ai.statusLabel.outcomeUnknown" };
    case "unknown":
      return { tone: "neutral", labelKey: "ai.statusLabel.unknown" };
    case "cancelled":
    case "canceled":
      return { tone: "neutral", labelKey: "ai.statusLabel.cancelled" };
    case "failed":
    case "failure":
    case "error":
    case "denied":
      return { tone: "danger", labelKey: "ai.statusLabel.failed" };
    case "disabled":
      return { tone: "neutral", labelKey: "ai.statusLabel.disabled" };
    case "draft":
      return { tone: "neutral", labelKey: "ai.statusLabel.draft" };
    case "published":
      return { tone: "success", labelKey: "ai.statusLabel.published" };
    case "archived":
      return { tone: "neutral", labelKey: "ai.statusLabel.archived" };
    default:
      return { tone: "neutral", labelKey: "ai.statusLabel.unknown" };
  }
}

export type RateLimitLike = {
  requests_per_minute?: number | null;
  tokens_per_minute?: number | null;
  max_concurrency?: number | null;
};

export function formatRateLimit(limit: RateLimitLike | null | undefined): string {
  if (!limit) return "—";
  const parts: string[] = [];
  if (limit.requests_per_minute != null) {
    parts.push(`RPM ${limit.requests_per_minute}`);
  }
  if (limit.tokens_per_minute != null) {
    parts.push(`TPM ${formatTokenCount(limit.tokens_per_minute)}`);
  }
  if (limit.max_concurrency != null) {
    parts.push(`Conc ${limit.max_concurrency}`);
  }
  return parts.length > 0 ? parts.join(" · ") : "—";
}

export function formatTokenCount(value: number | null | undefined): string {
  const count = Number(value ?? 0);
  if (!Number.isFinite(count)) return "0";
  if (Math.abs(count) >= 1_000_000) {
    return `${trimFixed(count / 1_000_000)}M`;
  }
  if (Math.abs(count) >= 1_000) {
    return `${trimFixed(count / 1_000)}K`;
  }
  return String(Math.trunc(count));
}

export function formatCostMicros(value: number | null | undefined): string {
  const micros = Number(value ?? 0);
  if (!Number.isFinite(micros)) return "$0.0000";
  return `$${(micros / 1_000_000).toFixed(4)}`;
}

function trimFixed(value: number): string {
  return value.toFixed(1).replace(/\.0$/, "");
}
