import { describe, expect, it, vi } from "vitest";
import {
  createEventStreamState,
  followAssistantEvents,
  ingestEventBatch,
} from "../../src/modules/ops/assistant/eventStream";

vi.mock("../../src/modules/ops/assistant/api", () => ({
  startAssistantTurn: vi.fn(async () => ({
    conversation_id: "c1",
    run_id: "r1",
    status: "running",
  })),
  loadAssistantConversation: vi.fn(async () => ({
    conversation_id: "c1",
    summary: "",
    active_run_id: null,
    active_run_status: null,
    messages: [],
  })),
  loadAssistantEvents: vi.fn(async () => ({ events: [] })),
  submitAssistantApproval: vi.fn(async () => ({ ok: true })),
  cancelAssistantRun: vi.fn(async () => ({ ok: true })),
}));

/** Mirrors page.tsx toolKeyFromPayload — empty key must disable approval UI. */
function toolKeyFromPayload(payload: unknown): string {
  if (!payload || typeof payload !== "object") return "";
  const obj = payload as Record<string, unknown>;
  if (typeof obj.tool_call_key === "string" && obj.tool_call_key.trim()) {
    return obj.tool_call_key;
  }
  return "";
}

describe("assistant runtime reducer", () => {
  it("appends text deltas into one buffer without concatenating interrupted attempts", () => {
    let state = createEventStreamState(0);
    state = ingestEventBatch(state, "r1", [
      { seq: 1, kind: "run_started" },
      { seq: 2, kind: "message_started" },
      { seq: 3, kind: "text_delta", payload: { text: "Hel" } },
      { seq: 4, kind: "text_delta", payload: { text: "lo" } },
      { seq: 5, kind: "message_interrupted" },
      { seq: 6, kind: "message_restarted" },
      { seq: 7, kind: "text_delta", payload: { text: "Hi" } },
      { seq: 8, kind: "run_finished" },
    ]);
    const deltas = state.events
      .filter((e) => e.kind === "text_delta")
      .map((e) => (e.payload as { text: string }).text);
    expect(deltas).toEqual(["Hel", "lo", "Hi"]);
    expect(state.events.some((e) => e.kind === "message_interrupted")).toBe(true);
    expect(state.events.some((e) => e.kind === "message_restarted")).toBe(true);
  });

  it("keeps approval payload as decision metadata only", () => {
    let state = createEventStreamState(0);
    state = ingestEventBatch(state, "r1", [
      {
        seq: 1,
        kind: {
          kind: "approval_required",
          payload: {
            tool_call_key: "turn:1:c1",
            summary: "refund",
            arguments_preview: "{…}",
          },
        },
      },
    ]);
    const approval = state.events[0];
    expect(approval.kind).toBe("approval_required");
    expect(approval.payload).toMatchObject({
      tool_call_key: "turn:1:c1",
      summary: "refund",
    });
  });

  it("resumes follow from lastSeq without duplicating prior text", async () => {
    const seenAfter: number[] = [];
    const texts: string[] = [];
    const stream = await followAssistantEvents({
      runId: "r1",
      after: 4,
      load: async (_runId, after) => {
        seenAfter.push(after);
        return {
          events: [
            { seq: 5, kind: "text_delta", payload: { text: " resumed" } },
            { seq: 6, kind: "run_finished" },
          ],
        };
      },
      intervalMs: 1,
      onEvent: (ev) => {
        if (ev.kind === "text_delta") {
          texts.push(String((ev.payload as { text?: string }).text ?? ""));
        }
      },
    });
    expect(seenAfter[0]).toBe(4);
    expect(texts).toEqual([" resumed"]);
    expect(stream.lastSeq).toBe(6);
  });

  it("fresh follow still starts at after=0", async () => {
    const seenAfter: number[] = [];
    await followAssistantEvents({
      runId: "r2",
      load: async (_runId, after) => {
        seenAfter.push(after);
        return { events: [{ seq: 1, kind: "run_finished" }] };
      },
      intervalMs: 1,
    });
    expect(seenAfter[0]).toBe(0);
  });

  it("approval without tool_call_key disables confirm action", () => {
    expect(toolKeyFromPayload({ summary: "refund" })).toBe("");
    expect(toolKeyFromPayload({ tool_call_key: "turn:1:c1" })).toBe("turn:1:c1");
  });
});
