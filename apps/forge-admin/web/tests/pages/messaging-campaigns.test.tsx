import { fireEvent, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { MessagingCampaignsPage } from "../../src/admin/modules/messaging/campaigns";

const listCampaigns = vi.fn(async () => ({ data: [], total: 0 }));
const sendCampaign = vi.fn(
  async (_body: unknown, _idempotencyKey?: string) => ({ data: { id: "campaign-1" } }),
);

vi.mock("@/forge-client", () => ({
  adminApi: {
    messagingCampaigns: () => listCampaigns(),
    sendMessagingCampaign: (body: unknown, idempotencyKey?: string) =>
      sendCampaign(body, idempotencyKey),
  },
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

  it("requires a final audience confirmation before sending a broadcast", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MessagingCampaignsPage />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    const composeButtons = await screen.findAllByRole("button", { name: /Compose/ });
    fireEvent.click(composeButtons[0]);
    fireEvent.change(screen.getByLabelText("Title"), {
      target: { value: "Maintenance notice" },
    });
    fireEvent.change(screen.getByLabelText("Body"), {
      target: { value: "The system will be unavailable at 22:00." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    expect((await screen.findAllByText("Confirm broadcast")).length).toBeGreaterThan(0);
    expect(sendCampaign).not.toHaveBeenCalled();
  });
});
