import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { CommandPalette } from "../../src/layout/CommandPalette";

const mocks = vi.hoisted(() => ({
  openTab: vi.fn(),
  close: vi.fn(),
  refreshTab: vi.fn(),
}));

vi.mock("@/runtime/menu-context", () => ({
  useMenus: () => ({
    flat: [
      {
        path: "/system/users",
        title: "用户",
        componentKey: "system.users",
        iconKey: "users",
        sort: 1,
      },
      {
        path: "/system/roles",
        title: "角色",
        componentKey: "system.roles",
        iconKey: "roles",
        sort: 2,
      },
    ],
  }),
}));

vi.mock("@/runtime/tab-context", () => ({
  useTabs: () => ({
    tabs: [
      {
        path: "/dashboard",
        title: "工作台",
        component_key: "dashboard",
        closable: false,
      },
      {
        path: "/system/roles",
        title: "角色",
        component_key: "system.roles",
        closable: true,
      },
    ],
    openTab: mocks.openTab,
    refreshTab: mocks.refreshTab,
  }),
}));

vi.mock("@/runtime/theme-context", () => ({
  useThemeSettings: () => ({
    effectiveDark: false,
    update: vi.fn(),
    lock: vi.fn(),
  }),
}));

vi.mock("@/ui/compact", () => ({
  useCompactLayout: () => ({ compact: false }),
}));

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

describe("CommandPalette", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  beforeEach(() => {
    mocks.openTab.mockClear();
    mocks.close.mockClear();
    mocks.refreshTab.mockClear();
  });

  it("groups navigation and activates the selected page with Enter", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <CommandPalette open onClose={mocks.close} />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    const input = await screen.findByRole("combobox");
    expect(
      [...document.querySelectorAll(".fa-command-group")].map(
        (node) => node.textContent,
      ),
    ).toEqual(["动作", "已打开页面", "全部页面"]);

    fireEvent.change(input, { target: { value: "用户" } });
    const option = screen.getByRole("option", { name: /用户/ });
    expect(option.getAttribute("aria-selected")).toBe("true");

    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => {
      expect(mocks.openTab).toHaveBeenCalledWith("/system/users");
      expect(mocks.close).toHaveBeenCalled();
    });
  });
});
