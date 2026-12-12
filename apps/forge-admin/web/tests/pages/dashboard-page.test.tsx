import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import i18n from "@/core/i18n";
import DashboardPage from "../../src/modules/dashboard/page";

const mocks = vi.hoisted(() => ({
  dashboardRequest: vi.fn(),
  monitorRequest: vi.fn(),
  readyRequest: vi.fn(),
}));

vi.mock("@/core/auth/identity", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/core/auth/identity")>();
  return {
    ...actual,
    useIdentity: () => ({ data: { displayName: "admin", id: "1" } }),
  };
});

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    dashboard: mocks.dashboardRequest,
    monitor: mocks.monitorRequest,
    ready: mocks.readyRequest,
  },
}));

vi.mock("@/runtime/tab-context", () => ({
  useTabs: () => ({ openTab: vi.fn() }),
}));

const stats = {
  users: 12,
  roles: 3,
  menus: 4,
  sessions: 5,
  login_today: 6,
  login_logs: 7,
  login_trend: [{ day_unix: 1_760_000_000, success: 2, failed: 1 }],
  role_distribution: [{ id: "role-1", name: "Admin", value: 12 }],
  recent_logins: [],
};

const monitor = {
  host: { arch: "x86_64", uptime_secs: 120 },
  cpu: { cores: 8, usage_percent: 12 },
  memory: { total: 100, used: 50, available: 50 },
  disks: [],
  process: { rss_bytes: 100, cpu_percent: 1, threads: 2 },
};

function pageTree(
  queryClient = new QueryClient(),
  mode: "visible" | "hidden" = "visible",
) {
  return (
    <QueryClientProvider client={queryClient}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <Activity mode={mode}>
              <DashboardPage />
            </Activity>
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>
  );
}

describe("DashboardPage data states", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  beforeEach(() => {
    mocks.dashboardRequest.mockReset();
    mocks.monitorRequest.mockReset();
    mocks.readyRequest.mockReset();
  });

  afterEach(cleanup);

  it("does not present pending panels as empty or unauthorized", async () => {
    mocks.dashboardRequest.mockReturnValue(new Promise(() => undefined));
    mocks.monitorRequest.mockReturnValue(new Promise(() => undefined));
    mocks.readyRequest.mockReturnValue(new Promise(() => undefined));

    render(pageTree());

    await waitFor(() => expect(mocks.dashboardRequest).toHaveBeenCalled());
    expect(screen.queryByText(i18n.t("dashboard.noTrend"))).toBeNull();
    expect(screen.queryByText(i18n.t("dashboard.noPermission"))).toBeNull();
    expect(document.querySelectorAll(".fa-sk-chart")).toHaveLength(1);
    expect(document.querySelectorAll(".fa-sk-list")).toHaveLength(2);
  });

  it("keeps successful metrics when the monitor query fails", async () => {
    mocks.dashboardRequest.mockResolvedValue({ data: stats });
    mocks.monitorRequest.mockRejectedValue(new Error("monitor offline"));
    mocks.readyRequest.mockResolvedValue({ status: "ready" });

    render(pageTree());

    await waitFor(() =>
      expect(document.querySelector(".fa-metric-value")?.textContent).toBe("12"),
    );
  });

  it("does not repeat dashboard reads when an Activity pane resumes", async () => {
    mocks.dashboardRequest.mockResolvedValue({ data: stats });
    mocks.monitorRequest.mockResolvedValue(monitor);
    mocks.readyRequest.mockResolvedValue({ status: "ready" });
    const queryClient = new QueryClient();
    const view = render(pageTree(queryClient));
    await waitFor(() =>
      expect(document.querySelector(".fa-metric-value")?.textContent).toBe("12"),
    );

    view.rerender(pageTree(queryClient, "hidden"));
    view.rerender(pageTree(queryClient, "visible"));

    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(mocks.dashboardRequest).toHaveBeenCalledTimes(1);
    expect(mocks.monitorRequest).toHaveBeenCalledTimes(1);
    expect(mocks.readyRequest).toHaveBeenCalledTimes(1);
  });

  it("reloads all dashboard resources from the refresh button", async () => {
    mocks.dashboardRequest.mockResolvedValue({ data: stats });
    mocks.monitorRequest.mockResolvedValue(monitor);
    mocks.readyRequest.mockResolvedValue({ status: "ready" });
    render(pageTree());
    await waitFor(() =>
      expect(document.querySelector(".fa-metric-value")?.textContent).toBe("12"),
    );
    await waitFor(() =>
      expect(document.querySelector(".fa-refresh-button")?.className).not.toContain(
        "ant-btn-loading",
      ),
    );

    fireEvent.click(document.querySelector(".fa-refresh-button")!);

    await waitFor(() => {
      expect(mocks.dashboardRequest).toHaveBeenCalledTimes(2);
      expect(mocks.monitorRequest).toHaveBeenCalledTimes(2);
      expect(mocks.readyRequest).toHaveBeenCalledTimes(2);
    });
  });
});
