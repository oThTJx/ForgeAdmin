import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { TabProvider, useTabs } from "@/runtime/tab-context";

const mocks = vi.hoisted(() => ({
  navigate: vi.fn(),
  prefetchComponent: vi.fn(),
  menus: {
    tree: [],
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
        componentKey: "system.users",
      },
    ],
  },
}));

vi.mock("react-router", () => ({
  useLocation: () => ({ pathname: "/system/users" }),
  useNavigate: () => mocks.navigate,
}));

vi.mock("@/runtime/menu-context", () => ({
  useMenus: () => mocks.menus,
}));

vi.mock("@/runtime/prefetch", () => ({
  prefetchComponent: mocks.prefetchComponent,
}));

vi.mock("@/core/auth/identity", () => ({
  useIdentity: () => ({ data: { id: "u1", product_id: "p1" } }),
}));

function OpenTabButton() {
  const { openTab } = useTabs();
  return (
    <button type="button" onClick={() => openTab("/system/users")}>
      Open active tab
    </button>
  );
}

describe("TabProvider", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  afterEach(() => {
    cleanup();
    mocks.navigate.mockClear();
    mocks.prefetchComponent.mockClear();
  });

  it("does not navigate when the requested tab is already active", () => {
    render(
      <I18nextProvider i18n={i18n}>
        <TabProvider>
          <OpenTabButton />
        </TabProvider>
      </I18nextProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "Open active tab" }));

    expect(mocks.navigate).not.toHaveBeenCalled();
    expect(mocks.prefetchComponent).toHaveBeenCalledWith("system.users");
  });
});
