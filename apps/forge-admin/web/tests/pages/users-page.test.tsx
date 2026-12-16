import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import UsersPage from "../../src/modules/system/users/page";
import {
  productAccessLabels,
  productIdsForUser,
  unresolvedRoleIds,
} from "../../src/modules/system/users/ProductAccess";

const fixtures = vi.hoisted(() => ({
  identity: { permissions: ["*"], domain: "platform" as const },
  users: [
    {
      id: "u-multi",
      username: "multi-role",
      status: "active",
      tenant: "t1",
      role_ids: ["r-commerce", "r-content"],
      is_super_admin: false,
    },
    {
      id: "u-none",
      username: "no-role",
      status: "active",
      tenant: "t1",
      role_ids: [],
      is_super_admin: false,
    },
    {
      // A deployment-wide session lists tenant users too: their `role_ids`
      // name tenant roles, which the deployment role list cannot resolve.
      id: "u-tenant",
      username: "tenant-role",
      status: "active",
      tenant: "t1",
      role_ids: ["t-tenant-admin"],
      is_super_admin: false,
    },
    {
      id: "u-mixed",
      username: "mixed-role",
      status: "active",
      tenant: "t1",
      role_ids: ["r-commerce", "t-tenant-admin"],
      is_super_admin: false,
    },
    {
      id: "u-plain",
      username: "product-less",
      status: "active",
      tenant: "t1",
      role_ids: ["r-plain"],
      is_super_admin: false,
    },
    {
      // Mixed ids cannot come from one membership today, but the 200-role page
      // can truncate a held role: the report must say so instead of hiding it.
      id: "u-mixed-plain",
      username: "mixed-plain",
      status: "active",
      tenant: "t1",
      role_ids: ["r-plain", "t-tenant-admin"],
      is_super_admin: false,
    },
  ],
  roles: [
    {
      id: "r-commerce",
      name: "Commerce Ops",
      product_id: "commerce.suite",
      system: false,
      data_scope: "self",
      menu_ids: [],
    },
    {
      id: "r-content",
      name: "Content Ops",
      product_id: "content.suite",
      system: true,
      data_scope: "self",
      menu_ids: [],
    },
    {
      id: "r-plain",
      name: "Plain Ops",
      product_id: null,
      system: false,
      data_scope: "self",
      menu_ids: [],
    },
  ],
  products: [
    {
      id: "commerce.suite",
      title: "Commerce Suite",
      title_i18n: { "zh-CN": "商城套件", "en-US": "Commerce Suite" },
      home_path: "/",
    },
    {
      id: "content.suite",
      title: "Content Suite",
      title_i18n: { "zh-CN": "内容套件", "en-US": "Content Suite" },
      home_path: "/",
    },
  ],
  calls: [] as string[],
}));

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
  useIdentity: () => ({ data: fixtures.identity }),
}));

vi.mock("@/runtime/forge-client", () => ({
  client: {
    get: async (path: string) => {
      fixtures.calls.push(path);
      if (path.startsWith("/admin/users")) {
        return { data: fixtures.users, total: fixtures.users.length };
      }
      if (path.startsWith("/admin/roles")) {
        return { data: fixtures.roles, total: fixtures.roles.length };
      }
      if (path === "/admin/products/mine") return { data: fixtures.products };
      return { data: [], total: 0 };
    },
    post: async (path: string) => {
      fixtures.calls.push(`POST ${path}`);
      return { data: null };
    },
    put: async (path: string) => {
      fixtures.calls.push(`PUT ${path}`);
      return { data: null };
    },
    del: async (path: string) => {
      fixtures.calls.push(`DELETE ${path}`);
      return { ok: true };
    },
  },
  adminApi: {},
}));

const PRODUCT_ACCESS_ROLES = "/admin/roles?pagination[page]=1&pagination[pageSize]=200";

describe("product access helpers", () => {
  it("unions the products of the held roles, once each, in role order", () => {
    const roles = [
      { id: "a", product_id: "commerce.suite" },
      { id: "b", product_id: "content.suite" },
      { id: "c", product_id: "commerce.suite" },
      { id: "d", product_id: null },
      { id: "e", product_id: "mall.suite" },
    ];
    expect(productIdsForUser(["c", "a", "b", "d"], roles)).toEqual([
      "commerce.suite",
      "content.suite",
    ]);
    // An unknown role id proves nothing about products.
    expect(productIdsForUser(["zzz"], roles)).toEqual([]);
    expect(productIdsForUser([], roles)).toEqual([]);
  });

  it("separates held role ids the role scope cannot resolve", () => {
    const roles = [
      { id: "a", product_id: "commerce.suite" },
      { id: "b", product_id: null },
    ];
    expect(unresolvedRoleIds(["a", "b"], roles)).toEqual([]);
    expect(unresolvedRoleIds(["a", "tenant-x"], roles)).toEqual(["tenant-x"]);
    expect(unresolvedRoleIds(["tenant-x", "tenant-y"], roles)).toEqual([
      "tenant-x",
      "tenant-y",
    ]);
  });

  it("resolves localized titles and falls back to the id", () => {
    const products = [
      { id: "commerce.suite", title: "Commerce Suite", title_i18n: { "zh-CN": "商城套件" } },
    ];
    expect(productAccessLabels(["commerce.suite"], products, "zh-CN")).toEqual([
      { id: "commerce.suite", label: "商城套件" },
    ]);
    expect(productAccessLabels(["commerce.suite"], products, "en-US")).toEqual([
      { id: "commerce.suite", label: "Commerce Suite" },
    ]);
    expect(productAccessLabels(["legacy.suite"], products, "en-US")).toEqual([
      { id: "legacy.suite", label: "legacy.suite" },
    ]);
  });
});

describe("UsersPage product access", () => {
  beforeAll(async () => {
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
    await i18n.changeLanguage("en-US");
  });

  afterEach(cleanup);

  beforeEach(() => {
    fixtures.calls.length = 0;
  });

  function renderPage() {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    return render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <UsersPage />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    );
  }

  function openAccessFor(username: string) {
    const row = screen.getByText(username).closest("tr") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: "Product access" }));
    return row;
  }

  it("keeps the report read-only and never calls the apps endpoint", async () => {
    renderPage();
    await screen.findByText("multi-role");

    openAccessFor("multi-role");

    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Commerce Suite");
    expect(within(dialog).queryAllByRole("checkbox")).toHaveLength(0);
    // `footer={null}`: the modal offers no OK / Save action at all.
    expect(within(dialog).queryByRole("button", { name: /^(ok|save)$/i })).toBeNull();
    expect(fixtures.calls.some((path) => path.includes("/apps"))).toBe(false);
  });

  it("shows the union of product titles derived from the user's two roles", async () => {
    renderPage();
    await screen.findByText("multi-role");

    // The role list is not read before the report opens (the table's own
    // relation lookup uses a different page size).
    expect(fixtures.calls).not.toContain(PRODUCT_ACCESS_ROLES);

    openAccessFor("multi-role");

    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Commerce Suite");
    expect(within(dialog).getByText("Content Suite")).toBeTruthy();
    await waitFor(() => expect(fixtures.calls).toContain(PRODUCT_ACCESS_ROLES));
    expect(fixtures.calls.some((path) => path.includes("/apps"))).toBe(false);
  });

  it("shows the no-roles state for a user without roles", async () => {
    renderPage();
    await screen.findByText("no-role");

    openAccessFor("no-role");

    const dialog = await screen.findByRole("dialog");
    expect(
      await within(dialog).findByText(
        "This user holds no roles; product access follows roles.",
      ),
    ).toBeTruthy();
    expect(fixtures.calls.some((path) => path.includes("/apps"))).toBe(false);
  });

  it("shows the empty state when the resolved roles carry no product", async () => {
    renderPage();
    await screen.findByText("product-less");

    openAccessFor("product-less");

    const dialog = await screen.findByRole("dialog");
    expect(
      await within(dialog).findByText(
        "The roles of this user carry no products.",
      ),
    ).toBeTruthy();
    expect(within(dialog).queryByText(/identity domain/)).toBeNull();
  });

  it("reports a tenant user's roles as outside the deployment role scope", async () => {
    renderPage();
    await screen.findByText("tenant-role");

    openAccessFor("tenant-role");

    const dialog = await screen.findByRole("dialog");
    expect(
      await within(dialog).findByText(/belong to another identity domain/),
    ).toBeTruthy();
    expect(within(dialog).queryByRole("list")).toBeNull();
    expect(fixtures.calls.some((path) => path.includes("/apps"))).toBe(false);
  });

  it("lists the resolvable products and names the roles left out of scope", async () => {
    renderPage();
    await screen.findByText("mixed-role");

    openAccessFor("mixed-role");

    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Commerce Suite");
    expect(
      await within(dialog).findByText(
        "1 held role(s) are outside the current role scope; their products are not listed.",
      ),
    ).toBeTruthy();
  });

  it("keeps the empty state honest when a held role is out of scope", async () => {
    renderPage();
    await screen.findByText("mixed-plain");

    openAccessFor("mixed-plain");

    const dialog = await screen.findByRole("dialog");
    expect(
      await within(dialog).findByText(
        "The roles of this user carry no products.",
      ),
    ).toBeTruthy();
    expect(within(dialog).getByText(/outside the current role scope/)).toBeTruthy();
    expect(within(dialog).queryByText(/identity domain/)).toBeNull();
  });
});
