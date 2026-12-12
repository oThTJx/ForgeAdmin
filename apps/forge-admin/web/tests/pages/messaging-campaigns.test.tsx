import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import MessagingCampaignsPage from "../../src/modules/ops/messaging/campaigns/page";

type CampaignRowStub = {
  id: string;
  title: string;
  body: string;
  level: string;
  status: string;
  audience_kind: string;
  created_at_unix: number;
  stats?: Record<string, number>;
};

const listCampaigns = vi.fn(
  async (): Promise<{ data: CampaignRowStub[]; total: number }> => ({ data: [], total: 0 }),
);
const channelMocks = vi.hoisted(() => ({
  channels: vi.fn(),
}));
const getCampaign = vi.fn();
const sendCampaign = vi.fn(
  async (_body: unknown, _idempotencyKey?: string) => ({ data: { id: "campaign-1" } }),
);

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    messagingCampaigns: () => listCampaigns(),
    messagingChannels: channelMocks.channels,
    sendMessagingCampaign: (body: unknown, idempotencyKey?: string) =>
      sendCampaign(body, idempotencyKey),
    messagingCampaign: (id: string) => getCampaign(id),
    systemUsers: async () => ({ data: [], total: 0 }),
    systemRoles: async () => ({ data: [], total: 0 }),
    systemDepts: async () => ({ data: [], total: 0 }),
  },
}));

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
  useIdentity: () => ({ data: { permissions: ["*"] } }),
}));

function renderPage(client = new QueryClient()) {
  return render(
    <MemoryRouter>
      <QueryClientProvider client={client}>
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
}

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
    listCampaigns.mockReset().mockResolvedValue({ data: [], total: 0 });
    sendCampaign.mockClear();
    getCampaign.mockReset().mockResolvedValue({
      data: {
        id: "c1",
        title: "",
        body: "",
        level: "info",
        status: "draft",
        audience_kind: "all",
        created_at_unix: 0,
      },
      stats: { total: 0, pending: 0, sent: 0, failed: 0, skipped: 0 },
      truth: "accepted",
    });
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
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "requires a final audience confirmation before sending a broadcast",
    async () => {
      renderPage();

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
    await waitFor(() => expect(channelMocks.channels).toHaveBeenCalledTimes(1));
    await act(async () => {
      view.rerender(tree("hidden"));
    });
    await act(async () => {
      view.rerender(tree("visible"));
      await new Promise((resolve) => setTimeout(resolve, 1000));
    });

    expect(channelMocks.channels).toHaveBeenCalledTimes(1);
  }, 30_000);

  it("polls campaign detail while status is queued or sending", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    listCampaigns.mockResolvedValue({
      data: [
        {
          id: "c-live",
          title: "Live campaign",
          body: "Body",
          level: "info",
          status: "sending",
          audience_kind: "all",
          created_at_unix: 1,
          stats: { total: 2, pending: 1, sent: 1, failed: 0, skipped: 0 },
        },
      ],
      total: 1,
    });
    getCampaign.mockResolvedValue({
      data: {
        id: "c-live",
        title: "Live campaign",
        body: "Body",
        level: "info",
        status: "sending",
        audience_kind: "all",
        created_at_unix: 1,
      },
      stats: { total: 2, pending: 1, sending: 0, sent: 1, failed: 0, skipped: 0 },
      progress: { total: 2, pending: 1, sending: 0, sent: 1, failed: 0, skipped: 0 },
      truth: "in_flight",
    });

    renderPage(
      new QueryClient({
        defaultOptions: { queries: { retry: false } },
      }),
    );

    await waitFor(() => expect(listCampaigns).toHaveBeenCalled());
    fireEvent.click(await screen.findByText("Live campaign"));
    await waitFor(() => expect(getCampaign).toHaveBeenCalled());
    const firstCalls = getCampaign.mock.calls.length;
    await vi.advanceTimersByTimeAsync(2_100);
    await waitFor(() => expect(getCampaign.mock.calls.length).toBeGreaterThan(firstCalls));
    vi.useRealTimers();
  }, 30_000);

  it("shows in_flight rather than accepted while deliveries are pending", async () => {
    listCampaigns.mockResolvedValue({
      data: [
        {
          id: "c-flight",
          title: "In flight campaign",
          body: "Body",
          level: "info",
          status: "sending",
          audience_kind: "all",
          created_at_unix: 1,
        },
      ],
      total: 1,
    });
    getCampaign.mockResolvedValue({
      data: {
        id: "c-flight",
        title: "In flight campaign",
        body: "Body",
        level: "info",
        status: "sending",
        audience_kind: "all",
        created_at_unix: 1,
      },
      stats: { total: 2, pending: 1, sent: 1, failed: 0, skipped: 0 },
      progress: { total: 2, pending: 1, sent: 1, failed: 0, skipped: 0 },
      truth: "in_flight",
    });

    renderPage();
    await waitFor(() => expect(listCampaigns).toHaveBeenCalled());
    fireEvent.click(await screen.findByText("In flight campaign"));
    expect(await screen.findByText("In flight")).toBeTruthy();
    expect(screen.queryByText("Accepted")).toBeNull();
  }, 30_000);
});
