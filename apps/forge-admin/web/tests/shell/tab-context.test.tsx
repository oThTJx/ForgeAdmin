import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import type { Identity } from "@/core/platform/types";
import { TabProvider, useTabs } from "@/runtime/tab-context";

const mocks = vi.hoisted(() => ({
  navigate: vi.fn(),
  prefetchComponent: vi.fn(),
  pathname: "/system/users",
  identity: { id: "u1", product_id: "p1" } as Record<string, unknown>,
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
  useLocation: () => ({ pathname: mocks.pathname, search: "" }),
  useNavigate: () => mocks.navigate,
}));

vi.mock("@/runtime/menu-context", () => ({
  useMenus: () => mocks.menus,
}));

vi.mock("@/runtime/prefetch", () => ({
  prefetchComponent: mocks.prefetchComponent,
}));

vi.mock("@/core/auth/identity", () => ({
  useIdentity: () => ({ data: mocks.identity }),
}));

function OpenTabButton() {
  const { openTab } = useTabs();
  return (
    <button type="button" onClick={() => openTab("/system/users")}>
      Open active tab
    </button>
  );
}

function TabsProbe() {
  const { tabs } = useTabs();
  return <div data-testid="tabs">{tabs.map((tab) => tab.path).join("|")}</div>;
}

function renderShell() {
  return render(
    <I18nextProvider i18n={i18n}>
      <TabProvider>
        <OpenTabButton />
        <TabsProbe />
      </TabProvider>
    </I18nextProvider>,
  );
}

function tabsText(): string {
  return screen.getByTestId("tabs").textContent ?? "";
}

function tenantIdentity(tenantId: string): Identity {
  return {
    id: "u1",
    product_id: "p1",
    tenant_binding: { kind: "tenant", tenant_id: tenantId },
  };
}

function storedTabs(key: string): string[] {
  return JSON.parse(sessionStorage.getItem(key) ?? "[]") as string[];
}

describe("TabProvider", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    sessionStorage.clear();
    mocks.pathname = "/dashboard";
    mocks.identity = { id: "u1", product_id: "p1" };
  });

  afterEach(() => {
    cleanup();
    mocks.navigate.mockClear();
    mocks.prefetchComponent.mockClear();
  });

  it("does not navigate when the requested tab is already active", () => {
    mocks.pathname = "/system/users";
    renderShell();

    fireEvent.click(screen.getByRole("button", { name: "Open active tab" }));

    expect(mocks.navigate).not.toHaveBeenCalled();
    expect(mocks.prefetchComponent).toHaveBeenCalledWith("system.users");
  });

  it("keys open tabs by user, tenant and product", async () => {
    mocks.identity = tenantIdentity("t1");
    renderShell();

    await waitFor(() =>
      expect(storedTabs("forge_open_tabs:u1:t1:p1")).toEqual(["/dashboard"]),
    );
    expect(sessionStorage.getItem("forge_open_tabs:u1:none:p1")).toBeNull();
  });

  it("scopes tabs by the real tenant binding, never by a flat projection", async () => {
    // `/admin/session` only emits `tenant_binding`; a flat `tenant_id` is not a
    // session fact and must not fork the tab scope.
    mocks.identity = { id: "u1", tenant_id: "t1", product_id: "p1" };
    sessionStorage.setItem("forge_open_tabs:u1:t1:p1", JSON.stringify(["/system/users"]));
    renderShell();

    await waitFor(() =>
      expect(storedTabs("forge_open_tabs:u1:none:p1")).toEqual(["/dashboard"]),
    );
    // The flat id never claimed the bound scope's entries.
    expect(storedTabs("forge_open_tabs:u1:t1:p1")).toEqual(["/system/users"]);
  });

  it("isolates tenants that share a user and product, and restores on switch back", async () => {
    sessionStorage.setItem(
      "forge_open_tabs:u1:t1:p1",
      JSON.stringify(["/system/users"]),
    );

    mocks.identity = tenantIdentity("t1");
    const first = renderShell();
    await waitFor(() => expect(tabsText()).toBe("/dashboard|/system/users"));
    first.unmount();

    mocks.identity = tenantIdentity("t2");
    const second = renderShell();
    await waitFor(() => expect(tabsText()).toBe("/dashboard"));
    await waitFor(() =>
      expect(storedTabs("forge_open_tabs:u1:t2:p1")).toEqual(["/dashboard"]),
    );
    expect(storedTabs("forge_open_tabs:u1:t1:p1")).toEqual([
      "/dashboard",
      "/system/users",
    ]);
    second.unmount();

    mocks.identity = tenantIdentity("t1");
    renderShell();
    await waitFor(() => expect(tabsText()).toBe("/dashboard|/system/users"));
  });
});
