import { describe, expect, it, vi } from "vitest";
import { ingestEventBatch, createEventStreamState } from "../../src/admin/modules/assistant/eventStream";

vi.mock("../../src/admin/modules/assistant/api", () => ({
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
});
