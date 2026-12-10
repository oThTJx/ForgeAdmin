import { cleanup, fireEvent, render, screen } from "@testing-library/react";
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

describe("payment admin surfaces in Chinese", () => {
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
    await i18n.changeLanguage("zh-CN");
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
          display_name: "小程序演示",
          enabled: true,
        },
      ],
    });
    api.merchants.mockResolvedValue({ data: [] });
    api.trustKeys.mockResolvedValue({ data: [] });
    api.bindings.mockResolvedValue({ data: [] });
    api.methods.mockResolvedValue({ data: [] });
    api.attempts.mockResolvedValue({ data: [] });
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
    api.refunds.mockResolvedValue({ data: [] });
  });

  afterEach(() => cleanup());

  it("renders payment configuration with Chinese tabs, cards, and provider labels", async () => {
    wrap(<PaymentConfigPage />);
    await screen.findByText("小程序演示");
    expect(screen.getByRole("tab", { name: "应用" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "商户" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "验签公钥" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "绑定" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "支付方式" })).toBeTruthy();
    expect(screen.getByText("支付应用")).toBeTruthy();
    expect(screen.getByText("新建应用")).toBeTruthy();
    expect(screen.getByText("微信支付")).toBeTruthy();
    expect(screen.getByRole("columnheader", { name: "应用" })).toBeTruthy();
    expect(screen.queryByText("Applications")).toBeNull();
  });

  it("renders the operations surface in Chinese with translated statuses", async () => {
    wrap(<PaymentOperationsPage />);
    expect(await screen.findByRole("tab", { name: "支付尝试" })).toBeTruthy();
    expect(screen.getByRole("columnheader", { name: "尝试 ID" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "回调通知" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "退款" })).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: "回调通知" }));
    expect(await screen.findByText("已应用")).toBeTruthy();
    expect(screen.getByRole("button", { name: "重新处理" })).toBeTruthy();
    expect(screen.queryByText("Notifications")).toBeNull();
  });
});
