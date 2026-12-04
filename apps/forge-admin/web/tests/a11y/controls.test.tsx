import { render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { HeaderActions } from "../../src/layout/HeaderActions";

vi.mock("@refinedev/core", () => ({
  useGetIdentity: () => ({ data: { name: "admin", id: "1" } }),
  useLogout: () => ({ mutate: vi.fn() }),
}));

vi.mock("../../src/forge-client", () => ({
  adminApi: {
    notifications: async () => ({ data: [], unread: 0 }),
    markNotificationsRead: async () => undefined,
    markAllNotificationsRead: async () => undefined,
  },
  client: {
    post: async () => undefined,
  },
}));

describe("header icon-only controls", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  it("exposes a11y labels for settings, notifications, language, and search", () => {
    render(
      <MemoryRouter>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <HeaderActions onOpenCommand={() => undefined} onOpenSettings={() => undefined} />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </MemoryRouter>,
    );

    expect(screen.getByRole("button", { name: i18n.t("a11y.settings") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("a11y.notifications") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("a11y.language") })).toBeTruthy();
    expect(screen.getByRole("button", { name: i18n.t("a11y.search") })).toBeTruthy();
  });
});
