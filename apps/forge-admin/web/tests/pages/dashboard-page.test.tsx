import { render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { DashboardPage } from "../../src/pages/dashboard";

const mocks = vi.hoisted(() => ({
  dashboardRequest: vi.fn(() => new Promise<{ data: never }>(() => undefined)),
}));

vi.mock("@refinedev/core", () => ({
  useGetIdentity: () => ({ data: { name: "admin", id: "1" } }),
}));

vi.mock("../../src/forge-client", () => ({
  adminApi: {
    dashboard: mocks.dashboardRequest,
    monitor: () => new Promise(() => undefined),
    ready: () => new Promise(() => undefined),
  },
  authApi: {
    me: async () => ({ id: "1", username: "admin" }),
  },
}));

vi.mock("../../src/tab-context", () => ({
  useTabs: () => ({ openTab: vi.fn() }),
}));

describe("DashboardPage data states", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  it("does not present pending panels as empty or unauthorized", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <DashboardPage />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    await waitFor(() => expect(mocks.dashboardRequest).toHaveBeenCalled());
    expect(screen.queryByText(i18n.t("dashboard.noTrend"))).toBeNull();
    expect(screen.queryByText(i18n.t("dashboard.noPermission"))).toBeNull();
    expect(document.querySelectorAll(".fa-sk-chart")).toHaveLength(1);
    expect(document.querySelectorAll(".fa-sk-list")).toHaveLength(2);
  });
});
