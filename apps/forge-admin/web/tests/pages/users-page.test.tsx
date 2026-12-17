import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import UsersPage from "../../src/modules/system/users/page";
import { productAccessLabels } from "../../src/modules/system/users/ProductAccess";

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
      username: "no-products",
      status: "active",
      tenant: "t1",
      role_ids: ["r-plain"],
      is_super_admin: false,
    },
    {
      id: "u-unknown",
      username: "unknown-product",
      status: "active",
      tenant: "t1",
      role_ids: ["r-unknown"],
      is_super_admin: false,
    },
  ],
  /** The server report per user (`GET /admin/users/{id}/product-access`). */
  reports: {
    // A tenant user (role_ids are that tenant's roles): the server resolved
    // them in the tenant domain, so the console shows their products.
    "u-multi": {
      products: [
        {
          id: "commerce.suite",
          title: "Commerce Suite",
          title_i18n: { "zh-CN": "商城套件", "en-US": "Commerce Suite" },
        },
        {
          id: "content.suite",
          title: "Content Suite",
          title_i18n: { "zh-CN": "内容套件", "en-US": "Content Suite" },
        },
      ],
      unresolved_role_ids: [],
    },
    "u-none": { products: [], unresolved_role_ids: [] },
    // A role still points at a deleted product, and another id its domain
    // cannot resolve: the report states both.
    "u-unknown": {
      products: [{ id: "unknown.suite", title: "unknown.suite", unknown: true }],
      unresolved_role_ids: ["r-gone"],
    },
  } as Record<string, { products: unknown[]; unresolved_role_ids: string[] }>,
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
      const access = path.match(/^\/admin\/users\/([^/?]+)\/product-access$/);
      if (access) {
        const report = fixtures.reports[decodeURIComponent(access[1])];
        return { data: report ?? { products: [], unresolved_role_ids: [] } };
      }
      if (path.startsWith("/admin/users")) {
        return { data: fixtures.users, total: fixtures.users.length };
      }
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

/** The removed client-side role aggregation: a 200-row role catalog read. */
const LEGACY_ROLE_CATALOG_PAGE = "pageSize=200";

function productAccessCalls(): string[] {
  return fixtures.calls.filter((path) => path.includes("/product-access"));
}

describe("productAccessLabels", () => {
  it("resolves localized titles and falls back to the title, then the id", () => {
    const products = [
      {
        id: "commerce.suite",
        title: "Commerce Suite",
        title_i18n: { "zh-CN": "商城套件" },
      },
      { id: "content.suite", title: "Content Suite" },
      { id: "unknown.suite", title: "unknown.suite", unknown: true },
    ];
    expect(productAccessLabels(products, "zh-CN")).toEqual([
      { id: "commerce.suite", label: "商城套件" },
      { id: "content.suite", label: "Content Suite" },
      { id: "unknown.suite", label: "unknown.suite" },
    ]);
    expect(productAccessLabels(products, "en-US")[0]).toEqual({
      id: "commerce.suite",
      label: "Commerce Suite",
    });
    expect(productAccessLabels([], "en-US")).toEqual([]);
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

  it("reads one server report per user instead of the role catalog", async () => {
    renderPage();
    await screen.findByText("multi-role");
    // Nothing is read before the report opens.
    expect(productAccessCalls()).toHaveLength(0);

    openAccessFor("multi-role");

    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Commerce Suite");
    expect(within(dialog).getByText("Content Suite")).toBeTruthy();
    // One membership-based read, no client-side aggregation over roles.
    expect(productAccessCalls()).toEqual(["/admin/users/u-multi/product-access"]);
    expect(
      fixtures.calls.some((path) => path.includes(LEGACY_ROLE_CATALOG_PAGE)),
    ).toBe(false);
  });

  it("shows the empty state when the memberships grant no product", async () => {
    renderPage();
    await screen.findByText("no-products");

    openAccessFor("no-products");

    const dialog = await screen.findByRole("dialog");
    expect(
      await within(dialog).findByText(
        "The roles of this user carry no products.",
      ),
    ).toBeTruthy();
    expect(within(dialog).queryByRole("list")).toBeNull();
    expect(fixtures.calls.some((path) => path.includes("/apps"))).toBe(false);
  });

  it("keeps a dangling product id and names the unresolved roles", async () => {
    renderPage();
    await screen.findByText("unknown-product");

    openAccessFor("unknown-product");

    const dialog = await screen.findByRole("dialog");
    // The deleted product is shown by id instead of disappearing.
    await within(dialog).findByText("unknown.suite");
    expect(within(dialog).getByText(/could not be resolved/)).toBeTruthy();
  });
});
