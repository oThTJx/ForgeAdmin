import { describe, expect, it } from "vitest";
import {
  createEventStreamState,
  ingestEventBatch,
  parseAssistantEvent,
} from "../../src/admin/modules/assistant/eventStream";

describe("assistant event stream", () => {
  it("parses kind object and string forms", () => {
    const a = parseAssistantEvent(
      { seq: 1, kind: { kind: "text_delta", payload: { text: "hi" } } },
      "r1",
    );
    expect(a).toMatchObject({ seq: 1, kind: "text_delta", payload: { text: "hi" } });
    const b = parseAssistantEvent({ seq: 2, kind: "run_finished" }, "r1");
    expect(b).toMatchObject({ seq: 2, kind: "run_finished" });
  });

  it("ignores duplicate seq and detects gaps", () => {
    let state = createEventStreamState(0);
    state = ingestEventBatch(state, "r1", [
      { seq: 1, kind: "run_started" },
      { seq: 1, kind: "run_started" },
      { seq: 2, kind: "text_delta", payload: { text: "a" } },
    ]);
    expect(state.lastSeq).toBe(2);
    expect(state.events).toHaveLength(2);
    expect(state.gap).toBe(false);

    state = ingestEventBatch(state, "r1", [{ seq: 4, kind: "run_finished" }]);
    expect(state.gap).toBe(true);
    expect(state.lastSeq).toBe(2);
  });

  it("fails visibly on malformed JSON shape", () => {
    const bad = parseAssistantEvent("nope", "r1");
    expect(bad).toEqual({ error: "event must be an object" });
    const noKind = parseAssistantEvent({ seq: 1, kind: "weird" }, "r1");
    expect(noKind).toEqual({ error: "unknown event kind" });
  });

  it("reconnects after last sequence", () => {
    let state = createEventStreamState(0);
    state = ingestEventBatch(state, "r1", [
      { seq: 1, kind: "run_started" },
      { seq: 2, kind: "text_delta", payload: { text: "x" } },
    ]);
    const resume = createEventStreamState(state.lastSeq);
    const continued = ingestEventBatch(resume, "r1", [
      { seq: 3, kind: "run_finished" },
    ]);
    expect(continued.lastSeq).toBe(3);
    expect(continued.gap).toBe(false);
  });
});
