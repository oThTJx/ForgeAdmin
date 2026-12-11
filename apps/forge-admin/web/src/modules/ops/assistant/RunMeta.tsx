import { useQuery } from "@tanstack/react-query";
import { Typography } from "antd";
import { adminQueryKeys } from "@/core/query/keys";
import { loadAssistantRunSummary } from "./api";
import type {
  AssistantEventKind,
  AssistantRunSummary,
  AssistantTokenUsage,
} from "./types";

export type RunMetaLabels = {
  statusLabel: string;
  modelLabel: string;
  routeLabel: string;
  promptLabel: string;
  tokensLabel: string;
  latencyLabel: string;
  costLabel: string;
  unknownLabel: string;
};

export function formatTokens(
  usage: AssistantTokenUsage | null | undefined,
  unknownLabel: string,
): string {
  if (!usage) return unknownLabel;
  const input = Number.isFinite(usage.input_tokens) ? usage.input_tokens : null;
  const output = Number.isFinite(usage.output_tokens)
    ? usage.output_tokens
    : null;
  if (input == null || output == null) return unknownLabel;
  return `${input} / ${output}`;
}

export function formatCostMicros(
  costMicros: number | null | undefined,
  unknownLabel: string,
): string {
  if (costMicros == null || !Number.isFinite(costMicros)) return unknownLabel;
  return `$${(costMicros / 1_000_000).toFixed(6)}`;
}

export function formatLatencyMs(
  latencyMs: number | null | undefined,
  unknownLabel: string,
): string {
  if (latencyMs == null || !Number.isFinite(latencyMs)) return unknownLabel;
  return `${latencyMs} ms`;
}

export function displayValue(
  value: string | number | null | undefined,
  unknownLabel: string,
): string {
  if (value == null) return unknownLabel;
  const text = String(value).trim();
  return text ? text : unknownLabel;
}

export function shouldRefreshRunMeta(kind: AssistantEventKind | string): boolean {
  return (
    kind === "run_finished" ||
    kind === "run_cancelled" ||
    kind === "run_failed"
  );
}

export type RunMetaProps = RunMetaLabels & {
  summary: AssistantRunSummary;
};

function MetaPart({
  testId,
  label,
  value,
}: {
  testId?: string;
  label: string;
  value: string;
}) {
  return (
    <span title={label}>
      <Typography.Text type="secondary">{label}</Typography.Text>{" "}
      <span data-testid={testId}>{value}</span>
    </span>
  );
}

export function RunMeta({
  summary,
  statusLabel,
  modelLabel,
  routeLabel,
  promptLabel,
  tokensLabel,
  latencyLabel,
  costLabel,
  unknownLabel,
}: RunMetaProps) {
  return (
    <div
      data-testid="assistant-run-meta"
      style={{
        display: "flex",
        flexWrap: "wrap",
        gap: "4px 12px",
        fontSize: 12,
        lineHeight: 1.5,
      }}
    >
      <MetaPart
        label={statusLabel}
        value={displayValue(summary.status, unknownLabel)}
      />
      <MetaPart
        label={modelLabel}
        value={displayValue(summary.model, unknownLabel)}
      />
      <MetaPart
        label={routeLabel}
        value={displayValue(summary.route, unknownLabel)}
      />
      <MetaPart
        label={promptLabel}
        value={displayValue(summary.prompt_version, unknownLabel)}
      />
      <MetaPart
        label={tokensLabel}
        value={formatTokens(summary.usage, unknownLabel)}
      />
      <MetaPart
        testId="assistant-run-meta-latency"
        label={latencyLabel}
        value={formatLatencyMs(summary.latency_ms, unknownLabel)}
      />
      <MetaPart
        testId="assistant-run-meta-cost"
        label={costLabel}
        value={formatCostMicros(summary.cost_micros, unknownLabel)}
      />
    </div>
  );
}

export type AssistantRunMetaProps = RunMetaLabels & {
  runId: string | null | undefined;
  /** Bumped on stream deltas; must not trigger a refetch by itself. */
  deltaTick?: number;
};

export function AssistantRunMeta({
  runId,
  deltaTick: _deltaTick = 0,
  ...labels
}: AssistantRunMetaProps) {
  const enabled = Boolean(runId);
  const query = useQuery({
    queryKey: adminQueryKeys.assistant.run(runId ?? ""),
    queryFn: () => loadAssistantRunSummary(runId!),
    enabled,
    staleTime: 5_000,
  });

  if (!enabled || !query.data) return null;

  return <RunMeta summary={normalizeRunSummary(query.data)} {...labels} />;
}

function asNullableString(value: unknown): string | null {
  if (value == null) return null;
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  return null;
}

function asNullableNumber(value: unknown): number | null {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value === "string" && value.trim() && Number.isFinite(Number(value))) {
    return Number(value);
  }
  return null;
}

export function normalizeRunSummary(raw: AssistantRunSummary): AssistantRunSummary {
  const usage =
    raw.usage &&
    typeof raw.usage === "object" &&
    Number.isFinite(raw.usage.input_tokens) &&
    Number.isFinite(raw.usage.output_tokens)
      ? {
          input_tokens: raw.usage.input_tokens,
          output_tokens: raw.usage.output_tokens,
        }
      : null;
  return {
    run_id: String(raw.run_id ?? ""),
    status: asNullableString(raw.status) ?? "unknown",
    usage,
    model: asNullableString(raw.model),
    route: asNullableString(raw.route),
    prompt_version: asNullableString(raw.prompt_version),
    latency_ms: asNullableNumber(raw.latency_ms),
    cost_micros: asNullableNumber(raw.cost_micros),
  };
}
