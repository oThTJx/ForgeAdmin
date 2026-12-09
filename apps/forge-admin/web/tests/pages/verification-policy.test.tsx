import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { VerificationPolicyPanel } from "../../src/admin/modules/integrations/VerificationPolicyPanel";
import { adminQueryKeys } from "../../src/admin/query/keys";

const api = vi.hoisted(() => ({
  verificationPolicies: vi.fn(),
  putVerificationPolicy: vi.fn(),
  verificationTestMessages: vi.fn(),
  revealVerificationTestMessage: vi.fn(),
}));

vi.mock("@/forge-client", () => ({
  adminApi: { integrations: api },
}));

vi.mock("@/admin", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../src/admin")>()),
  useIdentity: () => ({ data: { permissions: ["*"] } }),
}));

function wrap() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <VerificationPolicyPanel channel="email" allowWrite />
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>,
  );
}

describe("VerificationPolicyPanel", () => {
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

  it("keys email and SMS test inboxes separately", () => {
    expect(adminQueryKeys.integrations.verificationTestMessages("email")).not.toEqual(
      adminQueryKeys.integrations.verificationTestMessages("sms"),
    );
  });

  it("saves a normalized allowlist and keeps channels isolated", async () => {
    wrap();
    await screen.findByRole("heading", { name: "Verification code testing" });
    expect(api.verificationPolicies).toHaveBeenCalled();
    const textarea = screen.getByRole("textbox");
    await waitFor(() =>
      expect((textarea as HTMLTextAreaElement).value).toBe("seed@example.com"),
    );
    fireEvent.change(textarea, {
      target: {
        value: " member@example.com, tester@example.com\nmember@example.com ",
      },
    });
    await waitFor(() =>
      expect((textarea as HTMLTextAreaElement).value).toContain("tester@example.com"),
    );
    fireEvent.click(screen.getByRole("button", { name: /Save verification policy/i }));
    await waitFor(() =>
      expect(api.putVerificationPolicy).toHaveBeenCalledWith("email", {
        test_mode: false,
        test_recipients: ["member@example.com", "tester@example.com"],
      }),
    );
  });

  it("lists masked test messages and reveals codes through the dedicated action", async () => {
    wrap();
    fireEvent.click(await screen.findByRole("button", { name: /Test inbox/i }));
    expect(await screen.findByText("m***@example.com")).toBeTruthy();
    expect(screen.queryByText("123456")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Reveal code/i }));
    await waitFor(() =>
      expect(api.revealVerificationTestMessage).toHaveBeenCalledWith("test-1"),
    );
    expect(await screen.findByText("123456")).toBeTruthy();
  });
});
