import { cleanup, render, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { NotificationBell } from "@/layout/NotificationBell";

const messagingInbox = vi.fn();
const sockets: Array<{
  onmessage: ((event: { data: string }) => void) | null;
  onclose: (() => void) | null;
  onerror: (() => void) | null;
  close: () => void;
}> = [];

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    messagingInbox: (...args: unknown[]) => messagingInbox(...args),
    markMessagingInboxRead: vi.fn(),
    markAllMessagingInboxRead: vi.fn(),
  },
}));

vi.mock("@/runtime/tab-context", () => ({
  useTabs: () => ({ openTab: vi.fn() }),
}));

vi.mock("@/ui/compact", () => ({
  useCompactLayout: () => ({ compact: false }),
}));

describe("NotificationBell gap catch-up", () => {
  beforeAll(async () => {
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
      value: () => ({
        matches: false,
        media: "",
        onchange: null,
        addListener: () => undefined,
        removeListener: () => undefined,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
        dispatchEvent: () => false,
      }),
    });
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    sockets.length = 0;
    messagingInbox.mockReset().mockImplementation(async (query: { afterSeq?: number } = {}) => {
      if (query.afterSeq != null) {
        return {
          data: [
            {
              id: "n2",
              title: "Caught up",
              body: "after gap",
              seq: query.afterSeq + 1,
              created_at_unix: 2,
            },
          ],
          unread: 1,
        };
      }
      return {
        data: [{ id: "n1", title: "First", body: "body", seq: 4, created_at_unix: 1 }],
        unread: 1,
      };
    });
    vi.stubGlobal(
      "WebSocket",
      class {
        onmessage: ((event: { data: string }) => void) | null = null;
        onclose: (() => void) | null = null;
        onerror: (() => void) | null = null;
        constructor() {
          sockets.push(this);
        }
        close() {}
      },
    );
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("refetches with after_seq after a realtime gap frame", async () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <NotificationBell />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(messagingInbox).toHaveBeenCalled());
    await waitFor(() => expect(sockets.length).toBeGreaterThan(0));
    sockets[0]!.onmessage?.({
      data: JSON.stringify({ type: "realtime.gap", after_seq: 4 }),
    });

    await waitFor(() =>
      expect(
        messagingInbox.mock.calls.some(
          (call) => (call[0] as { afterSeq?: number } | undefined)?.afterSeq === 4,
        ),
      ).toBe(true),
    );
  });
});
