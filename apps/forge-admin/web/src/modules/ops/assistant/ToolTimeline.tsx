import { Typography } from "antd";
import { CitationCard } from "./CitationCard";
import type { ToolTimelineItem } from "./types";

export type ToolTimelineProps = {
  items: ToolTimelineItem[];
  titleLabel: string;
  emptyLabel: string;
  failedLabel: string;
  headingFallback: string;
  decisionApprovedLabel: string;
  decisionRejectedLabel: string;
};

export function buildToolTimeline(
  events: Array<{ kind: string; payload?: unknown }>,
): ToolTimelineItem[] {
  const byKey = new Map<string, ToolTimelineItem>();
  for (const ev of events) {
    const payload =
      ev.payload && typeof ev.payload === "object"
        ? (ev.payload as Record<string, unknown>)
        : {};
    if (ev.kind === "tool_call_started") {
      const key = String(payload.tool_call_key ?? "");
      if (!key) continue;
      const tool =
        typeof payload.tool === "string"
          ? payload.tool
          : payload.tool && typeof payload.tool === "object"
            ? String((payload.tool as { name?: string }).name ?? "tool")
            : "tool";
      byKey.set(key, {
        toolCallKey: key,
        tool,
        status: "running",
        summary: "",
        argumentsPreview: payload.arguments_preview,
        decision: null,
        citations: [],
      });
    }
    if (ev.kind === "approval_decided") {
      const key = String(payload.tool_call_key ?? "");
      const item = byKey.get(key);
      if (!item) continue;
      item.decision = payload.approved === true ? "approve" : "reject";
    }
    if (ev.kind === "tool_result") {
      const key = String(payload.tool_call_key ?? "");
      const output =
        payload.output && typeof payload.output === "object"
          ? (payload.output as Record<string, unknown>)
          : payload;
      const citationsRaw = Array.isArray(output.citations) ? output.citations : [];
      const citations = citationsRaw
        .filter((c): c is Record<string, unknown> => !!c && typeof c === "object")
        .map((c) => ({
          path: String(c.path ?? ""),
          version: String(c.version ?? ""),
          heading: typeof c.heading === "string" ? c.heading : null,
          char_offset: Number(c.char_offset ?? 0),
          snippet: String(c.snippet ?? ""),
        }))
        .filter((c) => c.path);
      const existing = byKey.get(key) ?? {
        toolCallKey: key || `anon-${byKey.size}`,
        tool: String(output.tool ?? "tool"),
        status: "ok",
        summary: "",
        decision: null,
        citations: [],
      };
      existing.status = String(output.status ?? "ok");
      existing.summary = String(output.summary ?? "");
      existing.tool = String(output.tool ?? existing.tool);
      existing.citations = existing.status === "failed" ? [] : citations;
      byKey.set(existing.toolCallKey, existing);
    }
  }
  return Array.from(byKey.values());
}

export function ToolTimeline({
  items,
  titleLabel,
  emptyLabel,
  failedLabel,
  headingFallback,
  decisionApprovedLabel,
  decisionRejectedLabel,
}: ToolTimelineProps) {
  if (items.length === 0) {
    return (
      <div data-testid="assistant-tool-timeline">
        <Typography.Text type="secondary">{emptyLabel}</Typography.Text>
      </div>
    );
  }
  return (
    <div data-testid="assistant-tool-timeline" style={{ marginTop: 8 }}>
      <Typography.Text strong>{titleLabel}</Typography.Text>
      {items.map((item) => (
        <div
          key={item.toolCallKey}
          data-testid={`assistant-tool-item-${item.toolCallKey}`}
          style={{ marginTop: 8 }}
        >
          <Typography.Text>
            {item.tool}
            {item.status === "failed" ? ` · ${failedLabel}` : ""}
            {item.decision === "approve"
              ? ` · ${decisionApprovedLabel}`
              : item.decision === "reject"
                ? ` · ${decisionRejectedLabel}`
                : ""}
          </Typography.Text>
          {item.summary ? (
            <Typography.Paragraph type="secondary" style={{ marginBottom: 0 }}>
              {item.summary}
            </Typography.Paragraph>
          ) : null}
          {item.citations.map((c) => (
            <CitationCard
              key={`${c.path}:${c.char_offset}`}
              citation={c}
              headingFallback={headingFallback}
            />
          ))}
        </div>
      ))}
    </div>
  );
}
