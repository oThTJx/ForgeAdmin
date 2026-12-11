import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import MessagingCampaignsPage from "../../src/modules/ops/messaging/campaigns/page";

const listCampaigns = vi.fn(async () => ({ data: [], total: 0 }));
const channelMocks = vi.hoisted(() => ({
  channels: vi.fn(),
  suppressions: vi.fn(),
}));
const sendCampaign = vi.fn(
  async (_body: unknown, _idempotencyKey?: string) => ({ data: { id: "campaign-1" } }),
);

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    messagingCampaigns: () => listCampaigns(),
    messagingChannels: channelMocks.channels,
    messagingSuppressions: channelMocks.suppressions,
    sendMessagingCampaign: (body: unknown, idempotencyKey?: string) =>
      sendCampaign(body, idempotencyKey),
    messagingCampaign: async (id: string) => ({
      data: { id, title: "", body: "", level: "info", status: "draft", audience_kind: "all", created_at_unix: 0 },
      stats: { total: 0, pending: 0, sent: 0, failed: 0, skipped: 0 },
    }),
    systemUsers: async () => ({ data: [], total: 0 }),
    systemRoles: async () => ({ data: [], total: 0 }),
    systemDepts: async () => ({ data: [], total: 0 }),
  },
}));

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
  useIdentity: () => ({ data: { permissions: ["*"] } }),
}));

describe("MessagingCampaignsPage", () => {
  beforeAll(async () => {
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
      value: (query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addListener: () => undefined,
        removeListener: () => undefined,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
        dispatchEvent: () => false,
      }),
    });
    const getComputedStyle = window.getComputedStyle.bind(window);
    vi.spyOn(window, "getComputedStyle").mockImplementation((element) =>
      getComputedStyle(element),
    );
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    listCampaigns.mockClear();
    sendCampaign.mockClear();
    channelMocks.channels.mockReset().mockResolvedValue({
      data: {
        in_app: {
          configured: true,
          supports_transactional: true,
          supports_marketing: true,
        },
        email: {
          configured: true,
          supports_transactional: true,
          supports_marketing: true,
        },
        sms: {
          configured: true,
          supports_transactional: true,
          supports_marketing: true,
        },
      },
    });
    channelMocks.suppressions.mockReset().mockResolvedValue({
      data: [],
      total: 0,
    });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "requires a final audience confirmation before sending a broadcast",
    async () => {
      render(
        <MemoryRouter>
          <QueryClientProvider client={new QueryClient()}>
            <I18nextProvider i18n={i18n}>
              <ConfigProvider>
                <App>
                  <MessagingCampaignsPage />
                </App>
              </ConfigProvider>
            </I18nextProvider>
          </QueryClientProvider>
        </MemoryRouter>,
      );

      await waitFor(() => expect(listCampaigns).toHaveBeenCalled());
      const composeButtons = await screen.findAllByRole("button", {
        name: /Compose/i,
      });
      fireEvent.click(composeButtons[0]);
      fireEvent.change(await screen.findByLabelText("Title"), {
        target: { value: "Maintenance notice" },
      });
      fireEvent.change(screen.getByLabelText("Body"), {
        target: { value: "The system will be unavailable at 22:00." },
      });
      fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

      expect(
        (await screen.findAllByText("Confirm broadcast")).length,
      ).toBeGreaterThan(0);
      expect(sendCampaign).not.toHaveBeenCalled();
    },
    30_000,
  );

  it("does not repeat campaign reference reads when an Activity pane resumes", async () => {
    const queryClient = new QueryClient();
    const tree = (mode: "visible" | "hidden") => (
      <MemoryRouter>
        <QueryClientProvider client={queryClient}>
          <I18nextProvider i18n={i18n}>
            <ConfigProvider>
              <App>
                <Activity mode={mode}>
                  <MessagingCampaignsPage />
                </Activity>
              </App>
            </ConfigProvider>
          </I18nextProvider>
        </QueryClientProvider>
      </MemoryRouter>
    );

    const view = render(tree("visible"));
    await waitFor(() => expect(channelMocks.suppressions).toHaveBeenCalledTimes(1));
    view.rerender(tree("hidden"));
    view.rerender(tree("visible"));

    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(channelMocks.channels).toHaveBeenCalledTimes(1);
    expect(channelMocks.suppressions).toHaveBeenCalledTimes(1);
  }, 30_000);
});
