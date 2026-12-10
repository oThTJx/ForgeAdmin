import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { MailConfigPage } from "../../src/modules/infra/integrations/IntegrationsPage";
import { adminQueryKeys } from "@/core/query/keys";

const api = vi.hoisted(() => ({
  list: vi.fn(),
  put: vi.fn(),
  test: vi.fn(),
  disable: vi.fn(),
  verificationPolicies: vi.fn(),
  putVerificationPolicy: vi.fn(),
  verificationTestMessages: vi.fn(),
  revealVerificationTestMessage: vi.fn(),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: { integrations: api },
}));

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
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

const smtpProvider = {
  provider_key: "smtp",
  kind: "email",
  title: { "zh-CN": "SMTP 邮件", "en-US": "SMTP email" },
  description: { "zh-CN": "用于系统通知和业务邮件。", "en-US": "For system and business email." },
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
      help: { "zh-CN": "", "en-US": "" },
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
};

describe("verification policy inside the mail config form", () => {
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
    api.list.mockResolvedValue({ providers: [smtpProvider], catalog: [] });
    api.put.mockResolvedValue({});
    api.test.mockResolvedValue({ ok: true });
    api.disable.mockResolvedValue({ ok: true });
    api.verificationPolicies.mockResolvedValue({
      data: [
        {
          channel: "email",
          test_mode: false,
          test_recipients: ["seed@example.com"],
        },
        { channel: "sms", test_mode: true, test_recipients: [] },
      ],
    });
    api.putVerificationPolicy.mockResolvedValue({
      data: { channel: "email", test_mode: false, test_recipients: [] },
    });
    api.verificationTestMessages.mockResolvedValue({
      data: [
        {
          id: "test-1",
          challenge_key: "challenge-1",
          channel: "email",
          destination_masked: "m***@example.com",
          expires_at: 2_000,
          created_at: 1_000,
        },
      ],
    });
    api.revealVerificationTestMessage.mockResolvedValue({ code: "123456" });
  });

  afterEach(() => cleanup());

  it("renders the policy as part of the single provider form without its own save", async () => {
    wrap(<MailConfigPage />);
    await screen.findByRole("heading", { name: "Verification code testing" });
    expect(screen.getByPlaceholderText("tester@example.com")).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: /Save verification policy/i }),
    ).toBeNull();
    expect(
      screen.getAllByRole("button", { name: /^Save$/i }),
    ).toHaveLength(1);
  });

  it("saves provider settings and the normalized policy with one action", async () => {
    wrap(<MailConfigPage />);
    await screen.findByRole("heading", { name: "SMTP email" });
    const textarea = screen.getByPlaceholderText("tester@example.com") as HTMLTextAreaElement;
    await waitFor(() => expect(textarea.value).toBe("seed@example.com"));
    fireEvent.change(textarea, {
      target: {
        value: " member@example.com, tester@example.com\nmember@example.com ",
      },
    });
    const actions = screen.getByTestId("provider-actions");
    fireEvent.click(within(actions).getByRole("button", { name: /^Save$/i }));
    await waitFor(() => expect(api.put).toHaveBeenCalled());
    await waitFor(() =>
      expect(api.putVerificationPolicy).toHaveBeenCalledWith("email", {
        test_mode: false,
        test_recipients: ["member@example.com", "tester@example.com"],
      }),
    );
  });

  it("keys email and SMS test inboxes separately", () => {
    expect(adminQueryKeys.integrations.verificationTestMessages("email")).not.toEqual(
      adminQueryKeys.integrations.verificationTestMessages("sms"),
    );
  });

  it(
    "lists masked test messages and reveals codes through the test inbox",
    async () => {
      wrap(<MailConfigPage />);
      fireEvent.click(await screen.findByRole("button", { name: /Test inbox/i }));
      expect(await screen.findByText("m***@example.com")).toBeTruthy();
      expect(screen.queryByText("123456")).toBeNull();
      fireEvent.click(screen.getByRole("button", { name: /Reveal code/i }));
      await waitFor(() =>
        expect(api.revealVerificationTestMessage).toHaveBeenCalledWith("test-1"),
      );
      expect(await screen.findByText("123456")).toBeTruthy();
    },
    30_000,
  );
});
