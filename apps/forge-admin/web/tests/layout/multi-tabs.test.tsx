import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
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
import { MultiTabs } from "../../src/layout/MultiTabs";

const mocks = vi.hoisted(() => ({
  openTab: vi.fn(),
  closeTab: vi.fn(),
}));

const tabs = [
  {
    path: "/dashboard",
    title: "工作台",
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
    title: "用户管理",
    component_key: "system.users",
    closable: true,
    hidden: false,
    fixed: false,
    keepAlive: true,
    iframe: false,
    badgeDot: true,
    badgeText: "9",
  },
  {
    path: "/hidden",
    title: "隐藏页签",
    component_key: "hidden",
    closable: true,
    hidden: true,
    fixed: false,
    keepAlive: true,
    iframe: false,
    badgeDot: false,
  },
  {
    path: "/system/roles",
    title: "角色管理",
    component_key: "system.roles",
    closable: true,
    hidden: false,
    fixed: false,
    keepAlive: true,
    iframe: false,
    badgeDot: true,
  },
];

vi.mock("@/runtime/tab-context", () => ({
  useTabs: () => ({
    tabs,
    openTab: mocks.openTab,
    closeTab: mocks.closeTab,
    closeOthers: vi.fn(),
    closeLeft: vi.fn(),
    closeRight: vi.fn(),
    closeAll: vi.fn(),
    reorderTabs: vi.fn(),
    refreshTab: vi.fn(),
  }),
  useTabActivePath: () => "/dashboard",
}));

describe("MultiTabs", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  beforeEach(() => {
    mocks.openTab.mockClear();
    mocks.closeTab.mockClear();
  });

  afterEach(cleanup);

  it("keeps the horizontal scroll position when a visible tab receives focus", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MultiTabs />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    const tablist = await screen.findByRole("tablist");
    const rail =
      tablist.closest(".ant-tabs-nav-wrap") ?? tablist.parentElement;
    expect(rail).not.toBeNull();
    Object.defineProperties(rail!, {
      clientWidth: { configurable: true, value: 400 },
      scrollWidth: { configurable: true, value: 1000 },
    });
    rail!.scrollLeft = 300;
    expect(rail!.scrollLeft).toBe(300);

    const targetTab = screen.getByRole("tab", { name: "用户管理" });
    targetTab.focus();
    expect(document.activeElement).toBe(targetTab);

    expect(rail!.scrollLeft).toBe(300);
  });

  it("keeps hide_tab pages out of the tab strip", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MultiTabs />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    expect(await screen.findByRole("tab", { name: "用户管理" })).toBeTruthy();
    expect(screen.queryByRole("tab", { name: "隐藏页签" })).toBeNull();
  });

  it("renders badge text and badge dots from menu configuration", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MultiTabs />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    const usersTab = await screen.findByRole("tab", { name: "用户管理" });
    expect(usersTab.textContent).toContain("9");
    expect(usersTab.querySelector(".fa-tab-badge")).not.toBeNull();
    const rolesTab = screen.getByRole("tab", { name: "角色管理" });
    expect(rolesTab.querySelector(".fa-tab-badge-dot")).not.toBeNull();
  });

  it("moves focus and activates the adjacent tab with arrow keys", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MultiTabs />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    const activeTab = await screen.findByRole("tab", { name: "工作台" });
    activeTab.focus();
    fireEvent.keyDown(activeTab, { key: "ArrowRight" });

    expect(mocks.openTab).toHaveBeenCalledWith("/system/users");
    expect(document.activeElement?.textContent).toContain("用户管理");
  });
});
