import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Profiler, useState, type ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  AssistantComposer,
  AssistantTranscript,
  type ChatBubble,
} from "@/modules/ops/assistant/page";

function makeBubbles(count: number): ChatBubble[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `b${index}`,
    role: index % 2 === 0 ? "user" : "assistant",
    text: `Message ${index}`,
  }));
}

function Harness({
  onTranscriptRender,
  children,
}: {
  onTranscriptRender: () => void;
  children: ReactNode;
}) {
  return (
    <Profiler
      id="assistant-transcript"
      onRender={(_id, _phase, _actual, _base, _start, _commit) => {
        onTranscriptRender();
      }}
    >
      {children}
    </Profiler>
  );
}

describe("assistant composer isolation", () => {
  afterEach(cleanup);

  it("does not re-render the transcript when typing one character into the composer", () => {
    const bubbles = makeBubbles(200);
    const transcriptRenders = vi.fn();

    function Page() {
      const [stableBubbles] = useState(bubbles);
      return (
        <>
          <Harness onTranscriptRender={transcriptRenders}>
            <AssistantTranscript
              bubbles={stableBubbles}
              draftReply=""
              youLabel="You"
              systemLabel="System"
              botLabel="Bot"
              copyLabel="Copy"
              editLabel="Edit"
              regenerateLabel="Regenerate"
            />
          </Harness>
          <AssistantComposer
            placeholder="Ask"
            sendLabel="Send"
            onSend={() => undefined}
          />
        </>
      );
    }

    render(<Page />);
    const baseline = transcriptRenders.mock.calls.length;
    expect(baseline).toBeGreaterThan(0);

    fireEvent.change(screen.getByPlaceholderText("Ask"), {
      target: { value: "a" },
    });

    expect(transcriptRenders.mock.calls.length).toBe(baseline);
    expect(screen.getByText("Message 0")).toBeTruthy();
    expect(screen.getByText("Message 199")).toBeTruthy();
  });
});
