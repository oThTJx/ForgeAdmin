import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import {
  MailConfigPage,
  PaymentConfigPage,
} from "../../src/admin/modules/integrations/IntegrationsPage";
import { ProviderConsole } from "../../src/admin/modules/integrations/ProviderConsole";
import type { ProviderCard } from "../../src/admin/modules/integrations/model";

const api = vi.hoisted(() => ({
  list: vi.fn(),
  put: vi.fn(),
  test: vi.fn(),
  disable: vi.fn(),
  paymentEvents: vi.fn(),
  redrivePaymentEvent: vi.fn(),
}));

vi.mock("@/forge-client", () => ({
  adminApi: {
    integrations: api,
  },
}));

vi.mock("@/admin", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../src/admin")>()),
  useIdentity: () => ({ data: { permissions: ["*"] } }),
}));

function wrap(ui: React.ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <MemoryRouter>
      <QueryClientProvider client={client}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>{ui}</App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>
    </MemoryRouter>,
  );
}

describe("integration config workbench", () => {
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
    api.list.mockResolvedValue({
      providers: [
        {
          provider_key: "smtp",
          kind: "email",
          title: { "zh-CN": "SMTP 邮件", "en-US": "SMTP email" },
          description: {
            "zh-CN": "用于系统通知和业务邮件。",
            "en-US": "For system and business email.",
          },
          probe_mode: "delivery",
          secret_fields: ["password"],
          config_fields: ["host", "port", "tls", "from"],
          fields: [
            {
              key: "host",
              label: { "zh-CN": "SMTP 服务器", "en-US": "SMTP host" },
              control: "text",
              required: true,
              secret: false,
              options: [],
              placeholder: { "zh-CN": "", "en-US": "" },
              help: { "zh-CN": "", "en-US": "" },
              default_value: null,
            },
            {
              key: "port",
              label: { "zh-CN": "端口", "en-US": "Port" },
              control: "number",
              required: true,
              secret: false,
              options: [],
              placeholder: { "zh-CN": "", "en-US": "" },
              help: { "zh-CN": "", "en-US": "" },
              default_value: "587",
            },
            {
              key: "tls",
              label: { "zh-CN": "加密方式", "en-US": "TLS mode" },
              control: "select",
              required: true,
              secret: false,
              options: ["starttls", "ssl", "none"],
              placeholder: { "zh-CN": "", "en-US": "" },
              help: { "zh-CN": "", "en-US": "" },
              default_value: "starttls",
            },
            {
              key: "from",
              label: { "zh-CN": "发件人", "en-US": "From" },
              control: "email",
              required: true,
              secret: false,
              options: [],
              placeholder: { "zh-CN": "", "en-US": "" },
              help: { "zh-CN": "", "en-US": "" },
              default_value: null,
            },
            {
              key: "password",
              label: { "zh-CN": "密码", "en-US": "Password" },
              control: "password",
              required: false,
              secret: true,
              options: [],
              placeholder: { "zh-CN": "", "en-US": "" },
              help: {
                "zh-CN": "仅可写入，留空保留现有密码。",
                "en-US": "Write-only. Leave blank to keep the current password.",
              },
              default_value: null,
            },
          ],
          connection: {
            enabled: false,
            config: {
              host: "smtp.example.com",
              port: 587,
              tls: "starttls",
              from: "noreply@example.com",
            },
            status: "configured",
            source: "db",
            secrets_configured: ["password"],
          },
        },
      ],
      catalog: [],
    });
    api.put.mockResolvedValue({});
    api.test.mockResolvedValue({ ok: true });
    api.disable.mockResolvedValue({ ok: true });
    api.paymentEvents.mockResolvedValue({ data: [], total: 0 });
    api.redrivePaymentEvent.mockResolvedValue({ ok: true, status: "enqueued" });
  });

  afterEach(() => cleanup());

  it("loads only the requested provider kind", async () => {
    wrap(<MailConfigPage />);
    await screen.findByRole("heading", { name: "SMTP email" });
    expect(api.list).toHaveBeenCalledWith("email");
  });

  it(
    "clears a configured secret without rendering its value",
    async () => {
      wrap(<MailConfigPage />);
      await screen.findByRole("heading", { name: "SMTP email" });
      expect(screen.queryByDisplayValue(/smtp-secret/i)).toBeNull();

      fireEvent.click(screen.getByRole("button", { name: /Clear/i }));
      const actions = screen.getByTestId("provider-actions");
      fireEvent.click(within(actions).getByRole("button", { name: /^Save$/i }));

      await waitFor(() => expect(api.put).toHaveBeenCalled());
      expect(api.put).toHaveBeenCalledWith(
        "smtp",
        expect.objectContaining({
          enabled: false,
          secrets: { password: "" },
        }),
      );
      expect(screen.queryByText("smtp-secret")).toBeNull();
    },
    15_000,
  );

  it(
    "separates payment provider setup from callback processing",
    async () => {
      api.list.mockResolvedValue({
        providers: [
          {
            provider_key: "wechat_pay",
            kind: "payment",
            title: { "zh-CN": "微信支付", "en-US": "WeChat Pay" },
            description: {
              "zh-CN": "支付回调与结算事件。",
              "en-US": "Payment callbacks and settlement events.",
            },
            probe_mode: "validation",
            secret_fields: ["private_key"],
            config_fields: ["mch_id"],
            fields: [
              {
                key: "mch_id",
                label: { "zh-CN": "商户号", "en-US": "Merchant ID" },
                control: "text",
                required: true,
                secret: false,
                options: [],
                placeholder: { "zh-CN": "", "en-US": "" },
                help: { "zh-CN": "", "en-US": "" },
                default_value: null,
              },
              {
                key: "private_key",
                label: { "zh-CN": "商户私钥", "en-US": "Merchant private key" },
                control: "textarea",
                required: true,
                secret: true,
                options: [],
                placeholder: { "zh-CN": "", "en-US": "" },
                help: { "zh-CN": "", "en-US": "" },
                default_value: null,
              },
            ],
            connection: null,
          },
        ],
        catalog: [],
      });
      wrap(<PaymentConfigPage />);

      await screen.findByRole("heading", { name: "WeChat Pay" });
      fireEvent.click(screen.getByRole("tab", { name: /Callback processing/i }));

      await waitFor(() =>
        expect(api.paymentEvents).toHaveBeenCalledWith(
          expect.objectContaining({ start: 0, limit: 20 }),
        ),
      );
      expect(screen.queryByRole("heading", { name: "WeChat Pay" })).toBeNull();
      expect(
        screen.getByRole("heading", { name: "Payment callback events" }),
      ).toBeTruthy();
    },
    15_000,
  );

  it("renders ProviderConsole without a nested page heading", async () => {
    const localProvider: ProviderCard = {
      provider_key: "local",
      kind: "storage",
      title: { "zh-CN": "本地存储", "en-US": "Local storage" },
      description: {
        "zh-CN": "本地文件系统。",
        "en-US": "Local filesystem.",
      },
      probe_mode: "connectivity",
      secret_fields: [],
      config_fields: ["root"],
      fields: [
        {
          key: "root",
          label: { "zh-CN": "根目录", "en-US": "Root" },
          control: "text",
          required: true,
          secret: false,
          options: [],
          placeholder: { "zh-CN": "", "en-US": "" },
          help: { "zh-CN": "", "en-US": "" },
          default_value: "./data",
        },
      ],
      connection: {
        enabled: true,
        config: { root: "./data" },
        status: "verified",
        source: "manual",
        secrets_configured: [],
      },
    };
    const resource = {
      data: [localProvider],
      loading: false,
      initialLoading: false,
      error: null as string | null,
      reload: vi.fn(),
    };
    wrap(
      <ProviderConsole
        kind="storage"
        providers={[localProvider]}
        resource={resource as never}
        summary={{ configured: 1, active: 1, needsAttention: 0 }}
        allowWrite
        showSummaryHeading={false}
      />,
    );
    await screen.findByRole("button", { name: /Local storage/i });
    expect(screen.queryByRole("heading", { level: 1 })).toBeNull();
    expect(screen.getByLabelText(/Configuration overview/i)).toBeTruthy();
  });
});
