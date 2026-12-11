import { cleanup, render, screen } from "@testing-library/react";
import { ConfigProvider } from "antd";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ApprovalPanel,
  deriveApprovalUiState,
} from "../../src/modules/ops/assistant/ApprovalPanel";
import {
  StreamStatusBanner,
  type StreamBannerKind,
} from "../../src/modules/ops/assistant/StreamStatusBanner";
import { followAssistantEvents } from "../../src/modules/ops/assistant/eventStream";

afterEach(cleanup);

describe("deriveApprovalUiState", () => {
  it("marks missing tool_call_key as stale and disables approve", () => {
    const state = deriveApprovalUiState({
      required: { summary: "needs key" },
      nowUnix: 100,
    });
    expect(state.status).toBe("stale");
    expect(state.toolCallKey).toBeNull();
    expect(state.canApprove).toBe(false);
  });

  it("keeps pending approvals actionable before expiry", () => {
    const state = deriveApprovalUiState({
      required: {
        tool_call_key: "turn:1:call:a",
        summary: "docs.search",
        expires_at_unix: 200,
      },
      nowUnix: 100,
    });
    expect(state.status).toBe("pending");
    expect(state.canApprove).toBe(true);
  });

  it("marks expired approvals without a spinner", () => {
    const state = deriveApprovalUiState({
      required: {
        tool_call_key: "turn:1:call:a",
        summary: "docs.search",
        expires_at_unix: 50,
      },
      nowUnix: 100,
    });
    expect(state.status).toBe("expired");
    expect(state.canApprove).toBe(false);
    expect(state.busy).toBe(false);
  });

  it("applies deny decisions without a spinner", () => {
    const state = deriveApprovalUiState({
      required: {
        tool_call_key: "turn:1:call:a",
        summary: "docs.search",
        expires_at_unix: 200,
      },
      decided: {
        tool_call_key: "turn:1:call:a",
        approved: false,
      },
      nowUnix: 100,
    });
    expect(state.status).toBe("denied");
    expect(state.canApprove).toBe(false);
    expect(state.busy).toBe(false);
  });
});

describe("ApprovalPanel", () => {
  it("disables Approve when tool_call_key is missing and shows an error", () => {
    const state = deriveApprovalUiState({
      required: { summary: "broken" },
      nowUnix: 1,
    });
    render(
      <ConfigProvider>
        <ApprovalPanel
          state={state}
          approveLabel="Approve"
          denyLabel="Deny"
          errorLabel="Missing tool call key"
          pendingLabel="Waiting for approval"
          approvedLabel="Approved"
          deniedLabel="Denied"
          expiredLabel="Expired"
          staleLabel="Stale approval"
          onApprove={() => undefined}
          onDeny={() => undefined}
        />
      </ConfigProvider>,
    );
    expect(screen.getByTestId("assistant-approval-error").textContent).toContain(
      "Missing tool call key",
    );
    expect(
      screen.getByTestId("assistant-approval-approve").hasAttribute("disabled"),
    ).toBe(true);
  });

  it("shows denied status without a loading spinner", () => {
    const state = deriveApprovalUiState({
      required: {
        tool_call_key: "k1",
        summary: "tool",
        expires_at_unix: 999,
      },
      decided: { tool_call_key: "k1", approved: false },
      nowUnix: 1,
    });
    render(
      <ConfigProvider>
        <ApprovalPanel
          state={state}
          approveLabel="Approve"
          denyLabel="Deny"
          errorLabel="err"
          pendingLabel="Waiting for approval"
          approvedLabel="Approved"
          deniedLabel="Denied"
          expiredLabel="Expired"
          staleLabel="Stale approval"
          onApprove={() => undefined}
          onDeny={() => undefined}
        />
      </ConfigProvider>,
    );
    expect(screen.getByTestId("assistant-approval-status").textContent).toContain(
      "Denied",
    );
    expect(screen.queryByTestId("assistant-approval-spinner")).toBeNull();
  });
});

describe("StreamStatusBanner", () => {
  it.each([
    ["reconnecting", "Reconnecting…"],
    ["interrupted", "Interrupted"],
    ["failed", "Failed"],
    ["offline", "Offline"],
  ] as Array<[StreamBannerKind, string]>)(
    "renders %s banner",
    (kind, label) => {
      render(
        <ConfigProvider>
          <StreamStatusBanner kind={kind} label={label} />
        </ConfigProvider>,
      );
      expect(screen.getByTestId("assistant-stream-banner").textContent).toBe(
        label,
      );
    },
  );

  it("renders nothing when kind is null", () => {
    const { container } = render(
      <ConfigProvider>
        <StreamStatusBanner kind={null} label="hidden" />
      </ConfigProvider>,
    );
    expect(
      container.querySelector('[data-testid="assistant-stream-banner"]'),
    ).toBeNull();
  });
});

describe("followAssistantEvents transport fallback", () => {
  it("reports reconnecting on SSE failure then clears after JSON progress", async () => {
    const transports: string[] = [];
    const stream = await followAssistantEvents({
      runId: "r1",
      after: 0,
      intervalMs: 1,
      openSse: async () => {
        throw new Error("sse down");
      },
      load: async () => ({
        events: [
          { seq: 1, kind: "run_started" },
          { seq: 2, kind: "run_finished" },
        ],
      }),
      onTransport: (status) => {
        transports.push(status);
      },
    });
    expect(stream.lastSeq).toBe(2);
    expect(transports).toContain("reconnecting");
    expect(transports[transports.length - 1]).toBe("ok");
  });

  it("marks a seq gap without inventing missing events", async () => {
    const onEvent = vi.fn();
    const stream = await followAssistantEvents({
      runId: "r1",
      after: 0,
      intervalMs: 1,
      load: async () => ({
        events: [
          { seq: 1, kind: "run_started" },
          { seq: 3, kind: "run_finished" },
        ],
      }),
      onEvent,
    });
    expect(stream.gap).toBe(true);
    expect(stream.lastSeq).toBe(1);
    expect(onEvent).toHaveBeenCalledTimes(1);
    expect(onEvent.mock.calls[0]![0].kind).toBe("run_started");
  });
});
