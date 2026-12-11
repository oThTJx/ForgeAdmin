import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import MessagingSuppressionsPage from "../../src/modules/ops/messaging/suppressions/page";

const suppressions = vi.fn();
const permissions = vi.hoisted(() => ({ current: ["messaging.suppression.manage"] as string[] }));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    messagingSuppressions: () => suppressions(),
    addMessagingSuppression: vi.fn(),
    removeMessagingSuppression: vi.fn(),
  },
}));

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
  useIdentity: () => ({ data: { permissions: permissions.current } }),
}));

describe("MessagingSuppressionsPage", () => {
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
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    permissions.current = ["messaging.suppression.manage"];
    suppressions.mockReset().mockResolvedValue({
      data: [{ id: "s1", channel: "email", address: "a@example.com", reason: null }],
      total: 1,
    });
  });

  afterEach(() => {
    cleanup();
  });

  it("hides the suppress delete action without messaging.suppression.manage", async () => {
    permissions.current = ["messaging.delivery.read"];
    render(
      <MemoryRouter>
        <QueryClientProvider client={new QueryClient()}>
          <I18nextProvider i18n={i18n}>
            <ConfigProvider>
              <App>
                <MessagingSuppressionsPage />
              </App>
            </ConfigProvider>
          </I18nextProvider>
        </QueryClientProvider>
      </MemoryRouter>,
    );

    await waitFor(() => expect(suppressions).toHaveBeenCalled());
    expect(await screen.findByText("a@example.com")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Delete$/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Add opt-out/i })).toBeNull();
  });
});
