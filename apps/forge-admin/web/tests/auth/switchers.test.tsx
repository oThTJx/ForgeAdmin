import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import type { Identity } from "@/core/platform/types";
import { HeaderActions } from "../../src/layout/HeaderActions";

const fixtures = vi.hoisted(() => ({
  identity: {} as Record<string, unknown>,
  writes: [] as { path: string; body: unknown }[],
  navigations: [] as string[],
}));

vi.mock("@/core/auth/identity", () => ({
  useIdentity: () => ({ data: fixtures.identity }),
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

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    messagingInbox: async () => ({ data: [], unread: 0 }),
    markMessagingInboxRead: async () => undefined,
    markAllMessagingInboxRead: async () => undefined,
  },
  client: {
    post: async (path: string, body: unknown) => {
      fixtures.writes.push({ path, body });
      return {
        ok: true,
        scope: "tenant_base",
        product_id: null,
        product_selection_required: false,
      };
    },
  },
}));

/** Tenant-domain user holding two tenants and two products. */
const multiTenantMultiProduct: Identity = {
  id: "u1",
  displayName: "admin",
  domain: "tenant",
  tenant_binding: { kind: "tenant", tenant_id: "t1" },
  products: [
    { id: "commerce.suite", title: "Commerce Suite", home_path: "/" },
    { id: "content.suite", title: "Content Suite", home_path: "/" },
  ],
  memberships: [
    { tenant_id: "t1", name: "Acme" },
    { tenant_id: "t2", name: "Globex" },
  ],
};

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

/** jsdom cannot navigate; the tenant switch protocol is observed here instead. */
function stubLocationAssign() {
  Object.defineProperty(window, "location", {
    configurable: true,
    writable: true,
    value: {
      ...window.location,
      assign: (url: string) => fixtures.navigations.push(url),
    },
  });
}

function renderHeader() {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <HeaderActions
              compact={false}
              onOpenCommand={() => undefined}
              onOpenSettings={() => undefined}
            />
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>,
  );
}

async function openUserMenu() {
  fireEvent.click(screen.getByRole("button", { name: "Profile" }));
}

describe("user menu switchers", () => {
  beforeAll(async () => {
    stubMatchMedia();
    stubLocationAssign();
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    stubMatchMedia();
    fixtures.writes.length = 0;
    fixtures.navigations.length = 0;
  });

  afterEach(cleanup);

  it("keeps the tenant select out of the header and pairs both switches in the menu", async () => {
    fixtures.identity = multiTenantMultiProduct;
    renderHeader();

    expect(document.querySelector(".fa-tenant-switcher")).toBeNull();
    expect(screen.queryByRole("combobox")).toBeNull();

    await openUserMenu();
    expect(await screen.findByRole("menuitem", { name: "Switch system" })).toBeTruthy();
    // The submenu title's accessible name carries the expand-arrow label too.
    expect(screen.getByRole("menuitem", { name: /Switch tenant/ })).toBeTruthy();
  });

  it("keeps product entry for a single-product tenant session", async () => {
    fixtures.identity = {
      ...multiTenantMultiProduct,
      scope: "tenant_base",
      products: [multiTenantMultiProduct.products![0]],
    };
    renderHeader();

    await openUserMenu();
    expect(await screen.findByRole("menuitem", { name: /Switch tenant/ })).toBeTruthy();
    // Tenant base still needs an explicit product entry path even with one product.
    expect(await screen.findByRole("menuitem", { name: "Switch system" })).toBeTruthy();
  });

  it("drops the tenant switch for a single-membership session", async () => {
    fixtures.identity = { ...multiTenantMultiProduct, memberships: [{ tenant_id: "t1", name: "Acme" }] };
    renderHeader();

    await openUserMenu();
    expect(await screen.findByRole("menuitem", { name: "Switch system" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: /Switch tenant/ })).toBeNull();
  });

  it("binds the chosen tenant and lands on tenant_base", async () => {
    fixtures.identity = multiTenantMultiProduct;
    renderHeader();

    await openUserMenu();
    fireEvent.click(await screen.findByRole("menuitem", { name: /Switch tenant/ }));

    const current = await screen.findByRole("menuitem", { name: "Acme" });
    expect(current.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(screen.getByRole("menuitem", { name: "Globex" }));

    await waitFor(() => {
      expect(fixtures.writes).toEqual([
        {
          path: "/admin/session/tenant",
          body: { tenant_id: "t2", global: false },
        },
      ]);
    });
    expect(fixtures.navigations).toEqual(["/tenant"]);
  });
});
