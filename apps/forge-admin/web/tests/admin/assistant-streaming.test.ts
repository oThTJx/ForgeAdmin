import { describe, expect, it } from "vitest";

import { followAssistantEvents } from "@/admin/modules/assistant/eventStream";

/**
 * Assistant replies must stream.
 *
 * `followAssistantEvents` used to resolve only after the run finished, and the
 * page then replayed every `text_delta` inside one synchronous loop. React
 * batches those `setState` calls, so the user saw nothing for the whole run and
 * then the entire answer at once.
 */

const delta = (seq: number, text: string) => ({
  seq,
  kind: "text_delta",
  payload: { text },
});
const finished = (seq: number) => ({ seq, kind: "run_finished", payload: {} });

function textOf(event: { kind: string; payload: unknown }): string {
  if (event.kind !== "text_delta") return "";
  return String((event.payload as { text?: string } | null)?.text ?? "");
}

describe("assistant event streaming", () => {
  it("delivers a delta before the stream finishes polling", async () => {
    const received: string[] = [];
    let deliveredBeforeSecondPoll = false;
    let polls = 0;

    const load = async () => {
      polls += 1;
      if (polls === 2) deliveredBeforeSecondPoll = received.length >= 1;
      if (polls === 1) return { events: [delta(1, "Hel")] };
      if (polls === 2) return { events: [delta(2, "lo"), finished(3)] };
      return { events: [] };
    };

    const state = await followAssistantEvents({
      runId: "run-1",
      load,
      intervalMs: 1,
      onEvent: (event) => {
        const text = textOf(event);
        if (text) received.push(text);
      },
    });

    expect(received).toEqual(["Hel", "lo"]);
    expect(deliveredBeforeSecondPoll).toBe(true);
    expect(state.events).toHaveLength(3);
  });

  it("still returns the full event state when no listener is attached", async () => {
    let polls = 0;
    const load = async () => {
      polls += 1;
      if (polls === 1) return { events: [delta(1, "a"), finished(2)] };
      return { events: [] };
    };

    const state = await followAssistantEvents({ runId: "run-2", load, intervalMs: 1 });

    expect(state.events.map((e) => e.kind)).toEqual(["text_delta", "run_finished"]);
    expect(state.error).toBeNull();
  });
});