import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { PaymentConfigPage } from "../../src/admin/modules/payment/PaymentConfigPage";
import { PaymentOperationsPage } from "../../src/admin/modules/payment/PaymentOperationsPage";

const api = vi.hoisted(() => ({
  applications: vi.fn(),
  merchants: vi.fn(),
  trustKeys: vi.fn(),
  bindings: vi.fn(),
  methods: vi.fn(),
  attempts: vi.fn(),
  notifications: vi.fn(),
  redriveNotification: vi.fn(),
  refunds: vi.fn(),
  putApplication: vi.fn(),
  putMerchant: vi.fn(),
  putTrustKey: vi.fn(),
  putBinding: vi.fn(),
  putMethod: vi.fn(),
  reconcile: vi.fn(),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: { payment: api },
}));

function wrap(ui: React.ReactNode) {
  return render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>{ui}</App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>,
  );
}

describe("Payment admin surfaces", () => {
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
    for (const fn of Object.values(api)) fn.mockReset();
    api.applications.mockResolvedValue({
      data: [
        {
          id: "app_1",
          provider: "wechat",
          app_type: "wechat_mnp",
          app_id: "wx-once",
          display_name: "Mini Program",
          enabled: true,
        },
      ],
    });
    api.merchants.mockResolvedValue({ data: [] });
    api.trustKeys.mockResolvedValue({ data: [] });
    api.bindings.mockResolvedValue({ data: [] });
    api.methods.mockResolvedValue({ data: [] });
    api.attempts.mockResolvedValue({ data: [] });
    api.notifications.mockResolvedValue({ data: [] });
    api.refunds.mockResolvedValue({ data: [] });
  });

  afterEach(() => cleanup());

  it("configures methods against an existing application without a second AppID", async () => {
    wrap(<PaymentConfigPage />);
    await screen.findByText("Mini Program");
    fireEvent.click(screen.getByRole("tab", { name: "Methods" }));
    await screen.findByText("Payment methods");
    const activePanel = screen
      .getAllByRole("tabpanel")
      .find((panel) => !panel.hasAttribute("hidden"));
    expect(activePanel).toBeTruthy();
    expect(within(activePanel!).queryByText("AppID")).toBeNull();
  });

  it("locks provider identity fields when editing an existing application", async () => {
    wrap(<PaymentConfigPage />);
    await screen.findByText("Mini Program");
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    expect((await screen.findByLabelText("Provider")) as HTMLInputElement).toHaveProperty(
      "disabled",
      true,
    );
    expect(screen.getByLabelText("Application type")).toHaveProperty("disabled", true);
    expect(screen.getByLabelText("AppID")).toHaveProperty("disabled", true);
  });

  it("keeps attempts, notifications, and refunds on the operations surface", async () => {
    wrap(<PaymentOperationsPage />);
    expect(await screen.findByRole("tab", { name: "Attempts" })).toBeTruthy();
    expect(await screen.findByRole("columnheader", { name: "Attempt" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "Notifications" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "Refunds" })).toBeTruthy();
  });

  it("redrives only applied settlement notifications", async () => {
    api.notifications.mockResolvedValue({
      data: [
        {
          id: "ntf_1",
          provider_event_id: "evt_1",
          attempt_id: "pay_1",
          status: "applied",
          payload_sha256: "abc",
        },
      ],
    });
    api.redriveNotification.mockResolvedValue({ data: { status: "enqueued" } });
    wrap(<PaymentOperationsPage />);
    fireEvent.click(await screen.findByRole("tab", { name: "Notifications" }));
    fireEvent.click(await screen.findByRole("button", { name: "Redrive" }));
    await waitFor(() => expect(api.redriveNotification).toHaveBeenCalledWith("ntf_1"));
  });
});
