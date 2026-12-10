import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { HeaderActions } from "../../src/layout/HeaderActions";

vi.mock("@/core/auth/identity", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/core/auth/identity")>();
  return {
    ...actual,
    useIdentity: () => ({ data: { name: "admin", id: "1" } }),
  };
});

vi.mock("@/runtime/auth/auth-provider", () => ({
  useAuth: () => ({
    logout: vi.fn(),
    login: vi.fn(),
    identity: null,
    isLoading: false,
    isAuthenticated: true,
    refetch: vi.fn(),
  }),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    messagingInbox: async () => ({ data: [], unread: 0 }),
    markMessagingInboxRead: async () => undefined,
    markAllMessagingInboxRead: async () => undefined,
  },
  client: {
    post: async () => undefined,
  },
}));

function stubMatchMedia() {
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
}

describe("header icon-only controls", () => {
  beforeAll(async () => {
    stubMatchMedia();
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    stubMatchMedia();
  });

  afterEach(() => cleanup());

  it("exposes a11y labels for settings, notifications, language, search, fullscreen, and lock", () => {
    render(
      <MemoryRouter>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <HeaderActions
                compact={false}
                assistantPath="/ops/assistant"
                onOpenCommand={() => undefined}
                onOpenSettings={() => undefined}
              />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </MemoryRouter>,
    );

    expect(screen.getByRole("button", { name: i18n.t("a11y.settings") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("a11y.notifications") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("a11y.language") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("a11y.search") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("layout.fullscreen") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("lock.action") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("assistant.title") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("layout.profile") })).toBeTruthy();
  });

  it("keeps settings/lock/assistant reachable from the user menu when compact", () => {
    render(
      <MemoryRouter>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <HeaderActions
                compact
                assistantPath="/ops/assistant"
                onOpenCommand={() => undefined}
                onOpenSettings={() => undefined}
              />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </MemoryRouter>,
    );

    expect(screen.queryByRole("button", { name: i18n.t("layout.fullscreen") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: i18n.t("layout.profile") }));
    expect(screen.getByRole("menuitem", { name: i18n.t("layout.settings") })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: i18n.t("lock.action") })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: i18n.t("assistant.title") })).toBeTruthy();
  });
});
