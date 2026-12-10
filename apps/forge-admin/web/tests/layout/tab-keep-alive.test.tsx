import { I18nextProvider } from "react-i18next";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { TabKeepAlive } from "../../src/layout/TabKeepAlive";

const renderCounts = vi.hoisted(() => ({
  dashboard: 0,
  users: 0,
  roles: 0,
}));

const tabState = vi.hoisted(() => ({
  active: "/dashboard",
  tabs: [
    {
      path: "/dashboard",
      title: "Dashboard",
      title_i18n: null,
      component_key: "dashboard",
      closable: false,
      hidden: false,
      fixed: true,
      keepAlive: true,
      iframe: false,
      badgeDot: false,
    },
    {
      path: "/system/users",
      title: "Users",
      title_i18n: null,
      component_key: "users",
      closable: true,
      hidden: false,
      fixed: false,
      keepAlive: true,
      iframe: false,
      badgeDot: false,
    },
    {
      path: "/system/roles",
      title: "Roles",
      title_i18n: null,
      component_key: "roles",
      closable: true,
      hidden: false,
      fixed: false,
      keepAlive: true,
      iframe: false,
      badgeDot: false,
    },
  ],
  refreshTab: vi.fn(),
}));

vi.mock("@/runtime/menu-context", () => ({
  useMenus: () => ({
    flat: [
      {
        path: "/dashboard",
        title: "Dashboard",
        titleI18n: null,
        componentKey: "dashboard",
      },
      {
        path: "/system/users",
        title: "Users",
        titleI18n: null,
        componentKey: "users",
      },
      {
        path: "/system/roles",
        title: "Roles",
        titleI18n: null,
        componentKey: "roles",
      },
    ],
    error: null,
    loading: false,
    reload: vi.fn(),
  }),
}));

vi.mock("@/runtime/tab-context", async () => {
  const { createContext } = await import("react");
  return {
    useTabs: () => ({
      tabs: tabState.tabs,
      remountKeys: {},
      refreshTab: tabState.refreshTab,
    }),
    useTabActivePath: () => tabState.active,
    TabActiveContext: createContext(true),
  };
});

vi.mock("@/runtime/registry", () => ({
  componentRegistry: {
    dashboard: () => {
      renderCounts.dashboard += 1;
      return <div>Dashboard page</div>;
    },
    users: () => {
      renderCounts.users += 1;
      return <div>Users page</div>;
    },
    roles: () => {
      renderCounts.roles += 1;
      return <div>Roles page</div>;
    },
  },
}));

function renderTabShell() {
  return (
    <I18nextProvider i18n={i18n}>
      <TabKeepAlive />
    </I18nextProvider>
  );
}

const defaultTabs = () => [
  {
    path: "/dashboard",
    title: "Dashboard",
    title_i18n: null,
    component_key: "dashboard",
    closable: false,
    hidden: false,
    fixed: true,
    keepAlive: true,
    iframe: false,
    badgeDot: false,
  },
  {
    path: "/system/users",
    title: "Users",
    title_i18n: null,
    component_key: "users",
    closable: true,
    hidden: false,
    fixed: false,
    keepAlive: true,
    iframe: false,
    badgeDot: false,
  },
  {
    path: "/system/roles",
    title: "Roles",
    title_i18n: null,
    component_key: "roles",
    closable: true,
    hidden: false,
    fixed: false,
    keepAlive: true,
    iframe: false,
    badgeDot: false,
  },
];

describe("TabKeepAlive", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    tabState.active = "/dashboard";
    tabState.tabs = defaultTabs();
    renderCounts.dashboard = 0;
    renderCounts.users = 0;
    renderCounts.roles = 0;
  });

  afterEach(cleanup);

  it("does not rerender cached page bodies when the active tab changes", () => {
    const { rerender } = render(renderTabShell());

    tabState.active = "/system/users";
    rerender(renderTabShell());
    tabState.active = "/system/roles";
    rerender(renderTabShell());

    expect(screen.getByText("Roles page").closest(".fa-tab-pane")?.hasAttribute("hidden"))
      .toBe(false);

    renderCounts.dashboard = 0;
    renderCounts.users = 0;
    renderCounts.roles = 0;

    tabState.active = "/system/users";
    rerender(renderTabShell());

    expect(renderCounts.dashboard).toBe(0);
    expect(renderCounts.users).toBe(0);
    expect(renderCounts.roles).toBe(0);
  });

  it("unmounts inactive keep_alive=false tabs", () => {
    tabState.tabs = tabState.tabs.map((tab) =>
      tab.path === "/system/users"
        ? { ...tab, keepAlive: false }
        : tab,
    );
    tabState.active = "/system/users";
    const { rerender } = render(renderTabShell());
    expect(screen.getByText("Users page")).toBeTruthy();

    tabState.active = "/system/roles";
    rerender(renderTabShell());
    expect(screen.queryByText("Users page")).toBeNull();
    expect(screen.getByText("Roles page")).toBeTruthy();
  });
});
