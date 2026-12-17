import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import type { MenuNode } from "@/core/menu/model";
import RolesPage from "../../src/modules/system/roles/page";
import {
  dataScopeOptions,
  defaultMenuSelection,
  flattenMenuTree,
  isForeignProductRole,
  isSystemRole,
  roleMenuTreeData,
  roleProductLabel,
  roleWriteBody,
} from "../../src/modules/system/roles/model";

const fixtures = vi.hoisted(() => ({
  identity: {
    permissions: [
      "system.role.access",
      "system.role.update",
      "system.role.delete",
      "system.product.update",
    ] as string[],
    domain: "tenant" as "tenant" | "platform",
    product_id: "commerce.suite" as string | null,
  },
  roles: [
    {
      id: "r-system",
      name: "Commerce Admin",
      product_id: "commerce.suite",
      system: true,
      data_scope: "all",
      menu_ids: ["system"],
      remark: null,
      status: "active",
      sort: 0,
    },
    {
      id: "r-support",
      name: "Support",
      product_id: "commerce.suite",
      system: false,
      data_scope: "self",
      menu_ids: ["system.users"],
      remark: "handles tickets",
      status: "active",
      sort: 3,
    },
    {
      id: "r-buttons",
      name: "Button grant",
      product_id: "commerce.suite",
      system: false,
      data_scope: "self",
      // A role may carry a grant target without the page it hangs under.
      menu_ids: ["button:system.role.create"],
      remark: null,
      status: "active",
      sort: 4,
    },
    {
      id: "r-crm",
      name: "Crm Operator",
      product_id: "crm.suite",
      system: false,
      data_scope: "self",
      menu_ids: ["system.users"],
      remark: null,
      status: "active",
      sort: 5,
    },
  ],
  menus: [
    {
      id: "system",
      parent_id: null,
      title: "System",
      title_i18n: { "zh-CN": "系统", "en-US": "System" },
      menu_type: "dir",
      sort: 1,
      children: [
        {
          id: "system.users",
          parent_id: "system",
          title: "Users",
          title_i18n: { "zh-CN": "用户", "en-US": "Users" },
          menu_type: "menu",
          sort: 1,
        },
        {
          id: "system.roles",
          parent_id: "system",
          title: "Roles",
          title_i18n: { "zh-CN": "角色", "en-US": "Roles" },
          menu_type: "menu",
          sort: 2,
          children: [
            {
              id: "button:system.role.create",
              parent_id: "system.roles",
              title: "Create",
              menu_type: "button",
              permission: "system.role.update",
              sort: 1,
            },
          ],
        },
      ],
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
      id: "crm.suite",
      title: "CRM Suite",
      title_i18n: { "zh-CN": "客户套件", "en-US": "CRM Suite" },
      home_path: "/crm",
    },
  ],
  writes: [] as { path: string; body: unknown }[],
}));

vi.mock("@/core/auth/identity", () => ({
  useIdentity: () => ({ data: fixtures.identity }),
}));

/** The shell owns navigation; the page only asks for the product tab. */
const openTab = vi.hoisted(() => vi.fn());
vi.mock("@/runtime/tab-context", () => ({
  useTabs: () => ({ openTab }),
}));

vi.mock("@/runtime/forge-client", () => ({
  client: {
    get: async (path: string) => {
      if (path.startsWith("/admin/roles")) {
        return { data: fixtures.roles, total: fixtures.roles.length };
      }
      // The editor reads the **role** purpose: the navigation reply strips
      // buttons, which are exactly what a business role has to be able to grant.
      if (path === "/admin/menus/tree?purpose=role") return { data: fixtures.menus };
      if (path === "/admin/products/mine") return { data: fixtures.products };
      throw new Error(`unexpected URL: ${path}`);
    },
    post: async (path: string, body: unknown) => {
      fixtures.writes.push({ path, body });
      return { data: body };
    },
    put: async (path: string, body: unknown) => {
      fixtures.writes.push({ path, body });
      return { data: body };
    },
    del: async () => ({ ok: true }),
  },
}));

const allMenuIds = [
  "system",
  "system.users",
  "system.roles",
  "button:system.role.create",
];

/** Stub translator: the locale dictionaries own the copy, tests own the keys. */
const translate = (key: string) => key;

/** The fixture forest is the session product's menu tree. */
const menus = fixtures.menus as MenuNode[];

describe("flattenMenuTree", () => {
  it("walks directories, pages and buttons in pre-order", () => {
    const flat = flattenMenuTree(menus);
    expect(flat.map((node) => node.id)).toEqual(allMenuIds);
    expect(flat.find((node) => node.id === "button:system.role.create")?.menu_type).toBe(
      "button",
    );
  });

  it("returns nothing for an empty forest", () => {
    expect(flattenMenuTree([])).toEqual([]);
  });
});

describe("defaultMenuSelection", () => {
  it("selects every node of a fresh role, buttons included", () => {
    expect(defaultMenuSelection(menus)).toEqual(allMenuIds);
  });

  it("stays empty when the session product has no menus", () => {
    expect(defaultMenuSelection([])).toEqual([]);
  });
});

describe("roleMenuTreeData", () => {
  it("localizes nested titles and keeps the button as a leaf", () => {
    const tree = roleMenuTreeData(menus, "zh-CN");
    expect(tree[0].title).toBe("系统");
    const rolesNode = (tree[0].children ?? []).find((node) => node.key === "system.roles");
    expect(rolesNode?.children?.[0]?.key).toBe("button:system.role.create");
    expect(rolesNode?.children?.[0]?.children).toBeUndefined();
  });
});

describe("roleProductLabel", () => {
  const business = { system: false, product_id: "commerce.suite" };

  it("reads a system row as following its product", () => {
    expect(
      roleProductLabel({ system: true, product_id: "commerce.suite" }, fixtures.products, "en-US", translate),
    ).toBe("roles.followProduct");
  });

  it("resolves the product title for an operator row", () => {
    expect(roleProductLabel(business, fixtures.products, "en-US", translate)).toBe(
      "Commerce Suite",
    );
    expect(roleProductLabel(business, fixtures.products, "zh-CN", translate)).toBe(
      "商城套件",
    );
  });

  it("keeps the id when the session does not know the product", () => {
    expect(
      roleProductLabel({ system: false, product_id: "unknown.suite" }, fixtures.products, "en-US", translate),
    ).toBe("unknown.suite");
    expect(roleProductLabel({ system: false, product_id: null }, [], "en-US", translate)).toBe("-");
  });
});

describe("isSystemRole", () => {
  it("treats only the derived flag as read-only", () => {
    expect(isSystemRole({ system: true })).toBe(true);
    expect(isSystemRole({ system: false })).toBe(false);
    expect(isSystemRole({})).toBe(false);
  });
});

describe("isForeignProductRole", () => {
  const row = { product_id: "crm.suite" };

  it("flags a row outside the deployment session's product", () => {
    expect(isForeignProductRole(row, "platform", "commerce.suite")).toBe(true);
    expect(isForeignProductRole(row, "platform", "crm.suite")).toBe(false);
  });

  it("never flags a tenant row: the server binds it to the session product", () => {
    expect(isForeignProductRole(row, "tenant", "commerce.suite")).toBe(false);
    expect(isForeignProductRole(row, undefined, "commerce.suite")).toBe(false);
  });
});

describe("dataScopeOptions", () => {
  it("offers custom only to keep an existing custom scope intact", () => {
    const values = dataScopeOptions({ data_scope: "self" }, translate).map(
      (option) => option.value,
    );
    expect(values).toEqual(["all", "dept_and_sub", "dept", "self"]);
    expect(
      dataScopeOptions({ data_scope: "custom" }, translate).map((option) => option.value),
    ).toContain("custom");
  });
});

describe("roleWriteBody", () => {
  const row = {
    id: "r1",
    name: "Support",
    menu_ids: ["system.users"],
    data_scope: "self",
    dept_ids: ["d1"],
    status: "disabled",
    sort: 5,
    product_id: "commerce.suite",
  };

  it("keeps the row status and sort the form does not expose", () => {
    expect(
      roleWriteBody({ name: " Support ", data_scope: "self", remark: " " }, ["m1"], {
        row,
        domain: "tenant",
      }),
    ).toEqual({
      name: "Support",
      data_scope: "self",
      remark: null,
      menu_ids: ["m1"],
      status: "disabled",
      sort: 5,
    });
  });

  it("echoes the row product unchanged on a deployment edit", () => {
    const body = roleWriteBody({ name: "Support", data_scope: "self" }, [], {
      row,
      domain: "platform",
      sessionProductId: "other.suite",
    });
    expect(body.product_id).toBe("commerce.suite");
  });

  it("binds a deployment create to the session product", () => {
    const body = roleWriteBody({ name: "Ops", data_scope: "dept" }, [], {
      row: null,
      domain: "platform",
      sessionProductId: "commerce.suite",
    });
    expect(body.product_id).toBe("commerce.suite");
    expect(body.status).toBe("active");
    expect(body.sort).toBe(0);
  });

  it("omits the product for tenant writes and carries stored departments for custom", () => {
    const tenant = roleWriteBody({ name: "Ops", data_scope: "custom" }, [], {
      row,
      domain: "tenant",
      sessionProductId: "commerce.suite",
    });
    expect(tenant).not.toHaveProperty("product_id");
    expect(tenant.dept_ids).toEqual(["d1"]);
  });

  it("drops departments when the scope leaves custom", () => {
    const body = roleWriteBody({ name: "Ops", data_scope: "dept" }, [], { row });
    expect(body).not.toHaveProperty("dept_ids");
  });
});

describe("RolesPage", () => {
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
    openTab.mockClear();
    // Only the deployment console sees every product's roles; every other test
    // runs as the tenant session the page normally serves.
    fixtures.identity.domain = "tenant";
    fixtures.identity.product_id = "commerce.suite";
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
              <RolesPage />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    );
  }

  it("shows the product provenance and disables system rows", async () => {
    renderPage();

    const systemName = await screen.findByText("Commerce Admin");
    const systemRow = systemName.closest("tr");
    expect(systemRow).not.toBeNull();
    expect(within(systemRow as HTMLElement).getByText("Follows product")).toBeTruthy();
    const systemEdit = within(systemRow as HTMLElement).getByRole("button", {
      name: "Edit",
    }) as HTMLButtonElement;
    const systemDelete = within(systemRow as HTMLElement).getByRole("button", {
      name: "Delete",
    }) as HTMLButtonElement;
    expect(systemEdit.disabled).toBe(true);
    expect(systemDelete.disabled).toBe(true);

    const businessRow = screen.getByText("Support").closest("tr");
    const businessEdit = within(businessRow as HTMLElement).getByRole("button", {
      name: "Edit",
    }) as HTMLButtonElement;
    expect(businessEdit.disabled).toBe(false);
    await waitFor(() => {
      expect(
        within(businessRow as HTMLElement).getByText("Commerce Suite"),
      ).toBeTruthy();
    });
  });

  it("offers system rows a shortcut to the product that owns them", async () => {
    fixtures.identity.domain = "platform";
    renderPage();

    const systemRow = (await screen.findByText("Commerce Admin")).closest("tr");
    expect(systemRow).not.toBeNull();
    const productLink = within(systemRow as HTMLElement).getByRole("button", {
      name: "Edit product",
    });
    fireEvent.click(productLink);
    expect(openTab).toHaveBeenCalledWith("/system/products");

    // Business roles are edited in place; they do not link to the product page.
    const businessRow = screen.getByText("Support").closest("tr");
    expect(
      within(businessRow as HTMLElement).queryByRole("button", {
        name: "Edit product",
      }),
    ).toBeNull();
  });

  it("keeps the product shortcut out of a tenant session", async () => {
    renderPage();

    // The product surface is deployment-only, so the tenant console never
    // offers a link it cannot use.
    const systemRow = (await screen.findByText("Commerce Admin")).closest("tr");
    expect(systemRow).not.toBeNull();
    expect(
      within(systemRow as HTMLElement).queryByRole("button", {
        name: "Edit product",
      }),
    ).toBeNull();
  });

  it("hides the product shortcut without system.product.update", async () => {
    fixtures.identity.domain = "platform";
    const granted = fixtures.identity.permissions;
    fixtures.identity.permissions = granted.filter(
      (permission) => permission !== "system.product.update",
    );
    try {
      renderPage();

      const systemRow = (await screen.findByText("Commerce Admin")).closest("tr");
      expect(systemRow).not.toBeNull();
      expect(
        within(systemRow as HTMLElement).queryByRole("button", {
          name: "Edit product",
        }),
      ).toBeNull();
    } finally {
      fixtures.identity.permissions = granted;
    }
  });

  it("locks roles of another product in the deployment console", async () => {
    fixtures.identity.domain = "platform";
    renderPage();

    // The editor tree is the session product's ceiling: writing this row would
    // silently rewrite its menu ids against another product's tree.
    const foreignRow = (await screen.findByText("Crm Operator")).closest("tr");
    expect(foreignRow).not.toBeNull();
    const foreignEdit = within(foreignRow as HTMLElement).getByRole("button", {
      name: "Edit",
    }) as HTMLButtonElement;
    const foreignDelete = within(foreignRow as HTMLElement).getByRole("button", {
      name: "Delete",
    }) as HTMLButtonElement;
    expect(foreignEdit.disabled).toBe(true);
    expect(foreignDelete.disabled).toBe(true);

    fireEvent.mouseEnter(foreignEdit);
    await waitFor(() => {
      expect(screen.getByText("Switch product to edit")).toBeTruthy();
    });

    // The session product's own rows stay writable.
    const ownRow = screen.getByText("Support").closest("tr");
    const ownEdit = within(ownRow as HTMLElement).getByRole("button", {
      name: "Edit",
    }) as HTMLButtonElement;
    const ownDelete = within(ownRow as HTMLElement).getByRole("button", {
      name: "Delete",
    }) as HTMLButtonElement;
    expect(ownEdit.disabled).toBe(false);
    expect(ownDelete.disabled).toBe(false);
  });

  it("leaves tenant-domain rows writable: the server binds their product", async () => {
    renderPage();

    // A tenant write takes the session product server-side, so the row's own
    // product column never gates the buttons here.
    const row = (await screen.findByText("Crm Operator")).closest("tr");
    expect(row).not.toBeNull();
    expect(
      (
        within(row as HTMLElement).getByRole("button", {
          name: "Edit",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
  });

  it("checks every product menu node on create", async () => {
    renderPage();

    fireEvent.click(await screen.findByRole("button", { name: /New/i }));

    await waitFor(() => {
      expect(document.querySelectorAll(".ant-tree-checkbox-checked")).toHaveLength(
        allMenuIds.length,
      );
    });
    expect(
      screen.getByText(`${allMenuIds.length} permission(s) selected`),
    ).toBeTruthy();
  });

  it("backfills a stored button grant on edit", async () => {
    renderPage();

    const row = (await screen.findByText("Button grant")).closest("tr");
    expect(row).not.toBeNull();
    fireEvent.click(
      within(row as HTMLElement).getByRole("button", { name: "Edit" }),
    );

    // The button node only exists in the role-purpose reply: its checked box
    // proves both the backfill and that the editor serves grant targets.
    await waitFor(() => {
      const node = screen.getByText("Create").closest(".ant-tree-treenode");
      expect(node).not.toBeNull();
      expect(
        (node as HTMLElement).querySelector(".ant-tree-checkbox-checked"),
      ).not.toBeNull();
    });
    expect(screen.getByText("1 permission(s) selected")).toBeTruthy();
  });
});
