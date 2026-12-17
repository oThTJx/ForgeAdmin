import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import ProductsPage from "../../src/modules/console/products/page";
import {
  cascadeConfirmText,
  editorWarning,
  effectiveMenuIds,
  governanceWarning,
  missingGovernanceMenus,
  type EditorTranslator,
  type MenuTitleResolver,
} from "../../src/modules/console/products/editor";

const options = vi.hoisted(() => ({
  apps: [
    {
      app_key: "platform",
      title: "Platform",
      packs: [],
      menus: [
        { id: "system", title: "System", parent_id: null, menu_type: "dir" },
        { id: "system.users", title: "Users", parent_id: "system", menu_type: "page" },
        { id: "system.roles", title: "Roles", parent_id: "system", menu_type: "page" },
      ],
    },
    {
      app_key: "mall",
      title: "Mall Store",
      packs: [],
      menus: [
        { id: "mall", title: "Mall", parent_id: null, menu_type: "dir" },
        { id: "mall.orders", title: "Orders", parent_id: "mall", menu_type: "page" },
      ],
    },
  ],
  features: [],
}));

vi.mock("@/runtime/forge-client", () => ({
  client: {
    get: async (path: string) =>
      path === "/admin/product-catalog/options" ? { data: options } : { data: [] },
  },
}));

const apps = [
  {
    app_key: "platform",
    menus: [{ id: "system" }, { id: "system.users" }, { id: "system.roles" }],
  },
  { app_key: "mall", menus: [{ id: "mall" }, { id: "mall.orders" }] },
];

/** Menu titles as the options endpoint would return them. */
const titles: Record<string, string> = {
  system: "System",
  "system.users": "Users",
  "system.roles": "Roles",
  mall: "Mall",
  "mall.orders": "Orders",
};
const menuTitle: MenuTitleResolver = (id) => titles[id];

/** Stub translator: the locale dictionaries own the copy, tests own the keys. */
const translate: EditorTranslator = (key) => key;

/** Recording translator that exposes the parameters the helper interpolates. */
function recordingTranslator(): {
  t: EditorTranslator;
  calls: { key: string; params: Record<string, string | number> }[];
} {
  const calls: { key: string; params: Record<string, string | number> }[] = [];
  return {
    calls,
    t: (key, params) => {
      calls.push({ key, params });
      return key;
    },
  };
}

describe("missingGovernanceMenus", () => {
  it("reports nothing when both governance menus are present", () => {
    expect(missingGovernanceMenus(["system", "system.users", "system.roles"])).toEqual([]);
  });

  it("reports the user menu alone", () => {
    expect(missingGovernanceMenus(["system.roles", "mall"])).toEqual(["system.users"]);
  });

  it("reports the role menu alone", () => {
    expect(missingGovernanceMenus(["system.users"])).toEqual(["system.roles"]);
  });

  it("reports both when the ceiling carries neither", () => {
    expect(missingGovernanceMenus([])).toEqual(["system.users", "system.roles"]);
    expect(missingGovernanceMenus(["mall", "mall.orders"])).toEqual([
      "system.users",
      "system.roles",
    ]);
  });

  it("accepts any iterable of ids", () => {
    expect(missingGovernanceMenus(new Set(["system.users"]))).toEqual(["system.roles"]);
  });
});

describe("editorWarning", () => {
  it("stays silent when nothing is missing", () => {
    expect(editorWarning([], translate, menuTitle)).toBeNull();
  });

  it("asks the translator for the warning key and names the menus", () => {
    const { t, calls } = recordingTranslator();
    editorWarning(["system.users", "system.roles"], t, menuTitle);
    expect(calls).toEqual([
      {
        key: "products.governanceWarning",
        params: { menus: "Users, Roles" },
      },
    ]);
  });

  it("keeps an id the loaded options do not know", () => {
    const { t, calls } = recordingTranslator();
    editorWarning(["system.users", "system.retired"], t, menuTitle);
    expect(calls[0].params.menus).toBe("Users, system.retired");
  });

  it("keeps every id when no resolver is supplied", () => {
    const { t, calls } = recordingTranslator();
    editorWarning(["system.roles"], t);
    expect(calls[0].params.menus).toBe("system.roles");
  });
});

describe("cascadeConfirmText", () => {
  it("carries the tenant and role counts", () => {
    const { t, calls } = recordingTranslator();
    expect(cascadeConfirmText({ tenant_count: 3, role_count: 5 }, t)).toBe(
      "products.cascadeConfirm",
    );
    expect(calls).toEqual([
      {
        key: "products.cascadeConfirm",
        params: { tenants: 3, roles: 5 },
      },
    ]);
  });

  it("falls back to zero for products without usage", () => {
    const { t, calls } = recordingTranslator();
    cascadeConfirmText({}, t);
    expect(calls[0].params).toEqual({ tenants: 0, roles: 0 });
  });
});

describe("governanceWarning", () => {
  it("stays silent before any application is selected", () => {
    expect(governanceWarning("all", apps, [], {}, translate, menuTitle)).toBeNull();
  });

  it("stays silent when the options have not loaded (unknown is not missing)", () => {
    expect(governanceWarning("all", [], ["platform"], {}, translate, menuTitle)).toBeNull();
    expect(governanceWarning("explicit", [], ["platform"], {}, translate, menuTitle)).toBeNull();
  });

  it("stays silent for a selected key the options do not carry", () => {
    expect(governanceWarning("all", apps, ["ghost"], {}, translate, menuTitle)).toBeNull();
    expect(
      governanceWarning("all", apps, ["platform", "ghost"], {}, translate, menuTitle),
    ).toBeNull();
  });

  it("warns when a full application set lacks governance menus", () => {
    const text = governanceWarning("all", apps, ["mall"], {}, translate, menuTitle);
    expect(text).toBe("products.governanceWarning");
  });

  it("names the missing menus by title", () => {
    const { t, calls } = recordingTranslator();
    governanceWarning("all", apps, ["mall"], {}, t, menuTitle);
    expect(calls[0].params.menus).toBe("Users, Roles");
  });

  it("stays silent when the full ceiling keeps governance menus", () => {
    expect(governanceWarning("all", apps, ["platform"], {}, translate, menuTitle)).toBeNull();
  });

  it("follows the checked menus in explicit mode", () => {
    expect(
      governanceWarning(
        "explicit",
        apps,
        ["platform"],
        { platform: ["system.users"] },
        translate,
        menuTitle,
      ),
    ).toBe("products.governanceWarning");
    expect(
      governanceWarning(
        "explicit",
        apps,
        ["platform"],
        { platform: ["system.users", "system.roles"] },
        translate,
        menuTitle,
      ),
    ).toBeNull();
  });
});

describe("effectiveMenuIds", () => {
  it("takes every menu of the selected applications in all mode", () => {
    expect(effectiveMenuIds("all", apps, ["platform", "mall"], {})).toEqual([
      "system",
      "system.users",
      "system.roles",
      "mall",
      "mall.orders",
    ]);
  });

  it("takes only the checked menus in explicit mode", () => {
    expect(
      effectiveMenuIds("explicit", apps, ["platform", "mall"], {
        platform: ["system.users"],
        mall: ["mall.orders"],
      }),
    ).toEqual(["system.users", "mall.orders"]);
  });

  it("ignores unchecked applications and unknown keys", () => {
    expect(
      effectiveMenuIds("explicit", apps, ["mall"], { platform: ["system.roles"] }),
    ).toEqual([]);
    expect(effectiveMenuIds("all", apps, ["ghost"], {})).toEqual([]);
    expect(effectiveMenuIds("explicit", apps, ["mall"], {})).toEqual([]);
  });
});

describe("ProductsPage governance alert", () => {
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

  it("names the omitted menus by title once the options resolve", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <ProductsPage />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: /New/i }));
    const appField = await screen.findByLabelText("Applications");
    fireEvent.mouseDown(appField.closest(".ant-select") ?? appField);

    const dropdown = await waitFor(() => {
      const element = document.querySelector(".ant-select-dropdown");
      if (!element) throw new Error("application dropdown not open");
      return element as HTMLElement;
    });
    fireEvent.click(within(dropdown).getByText("Mall Store"));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Users, Roles");
    expect(alert.textContent).not.toContain("system.users");
  });
});
