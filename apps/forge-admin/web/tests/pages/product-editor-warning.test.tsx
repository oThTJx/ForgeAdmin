import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import ProductsPage from "../../src/modules/console/products/page";
import {
  availableCapabilityMenus,
  cascadeConfirmText,
  defaultCapabilitySelection,
  mergeCapabilitySelection,
  type EditorTranslator,
} from "../../src/modules/console/products/editor";

const options = vi.hoisted(() => ({
  apps: [
    {
      app_key: "forge.app.mall",
      title: "Mall Store",
      menus: [
        { id: "biz.mall", title: "Mall", parent_id: null, menu_type: "dir" },
        {
          id: "mall.orders",
          title: "Orders",
          parent_id: "biz.mall",
          menu_type: "menu",
          app_key: "forge.app.mall",
        },
      ],
    },
  ],
  base_menus: [
    { id: "system.users", title: "Users", parent_id: null, menu_type: "menu" },
    { id: "system.roles", title: "Roles", parent_id: null, menu_type: "menu" },
  ],
  capability_menus: [
    {
      id: "mall.orders",
      title: "Orders",
      parent_id: "biz.mall",
      menu_type: "menu",
      app_key: "forge.app.mall",
    },
  ],
  hosted_features: [
    {
      id: "forge.module.distribution",
      title: "Distribution",
      host_apps: ["forge.app.mall"],
      menus: [
        {
          id: "biz.distribution",
          title: "Distribution",
          parent_id: null,
          menu_type: "menu",
          owner_id: "forge.module.distribution",
        },
      ],
    },
  ],
}));

const putBodies: unknown[] = [];

vi.mock("@/runtime/forge-client", () => ({
  client: {
    get: async (path: string) =>
      path === "/admin/product-catalog/options" ? { data: options } : { data: [] },
    post: async (_path: string, body: unknown) => {
      putBodies.push(body);
      return { ok: true };
    },
    put: async (_path: string, body: unknown) => {
      putBodies.push(body);
      return { ok: true };
    },
    del: async () => ({ ok: true }),
  },
}));

/** Stub translator: the locale dictionaries own the copy, tests own the keys. */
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

describe("availableCapabilityMenus", () => {
  it("includes selected app menus and matching Hosted features", () => {
    const menus = availableCapabilityMenus(
      options.apps,
      ["forge.app.mall"],
      options.hosted_features,
      ["forge.module.distribution"],
    );
    expect(menus.map((menu) => menu.id)).toEqual([
      "biz.mall",
      "mall.orders",
      "biz.distribution",
    ]);
  });

  it("drops Hosted menus when no host app is selected", () => {
    const menus = availableCapabilityMenus(
      options.apps,
      [],
      options.hosted_features,
      ["forge.module.distribution"],
    );
    expect(menus).toEqual([]);
  });
});

describe("mergeCapabilitySelection", () => {
  it("keeps prior checks and defaults newly injected Hosted pages", () => {
    const available = availableCapabilityMenus(
      options.apps,
      ["forge.app.mall"],
      options.hosted_features,
      ["forge.module.distribution"],
    );
    const merged = mergeCapabilitySelection(
      ["mall.orders"],
      available,
      options.hosted_features[0].menus,
    );
    expect(merged).toEqual(["mall.orders", "biz.distribution"]);
  });

  it("drops checks that left the available set", () => {
    expect(
      mergeCapabilitySelection(["mall.orders", "gone"], options.apps[0].menus, []),
    ).toEqual(["mall.orders"]);
  });
});

describe("defaultCapabilitySelection", () => {
  it("skips directory nodes", () => {
    expect(defaultCapabilitySelection(options.apps[0].menus)).toEqual(["mall.orders"]);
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
});

describe("ProductsPage capability payload", () => {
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

  afterEach(() => {
    cleanup();
    putBodies.length = 0;
  });

  it("saves features and capability_menu_ids without menu_mode or packs", async () => {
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
    fireEvent.change(screen.getByLabelText("ID"), { target: { value: "commerce.suite" } });
    fireEvent.change(screen.getByLabelText(/Name|名称/i), {
      target: { value: "Commerce" },
    });

    const appField = await screen.findByLabelText("Applications");
    fireEvent.mouseDown(appField.closest(".ant-select") ?? appField);
    const appDropdown = await waitFor(() => {
      const element = document.querySelector(".ant-select-dropdown:not(.ant-select-dropdown-hidden)");
      if (!element) throw new Error("application dropdown not open");
      return element as HTMLElement;
    });
    fireEvent.click(within(appDropdown).getByText("Mall Store"));

    const featureField = await screen.findByLabelText(/Features|能力/i);
    fireEvent.mouseDown(featureField.closest(".ant-select") ?? featureField);
    const featureDropdown = await waitFor(() => {
      const elements = document.querySelectorAll(
        ".ant-select-dropdown:not(.ant-select-dropdown-hidden)",
      );
      const element = elements[elements.length - 1];
      if (!element) throw new Error("feature dropdown not open");
      return element as HTMLElement;
    });
    fireEvent.click(within(featureDropdown).getByText(/Distribution/));

    expect(screen.queryByLabelText(/Menu mode|菜单模式/i)).toBeNull();
    expect(screen.getByText(/Users/i)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /OK|Save|确定/i }));
    await waitFor(() => expect(putBodies.length).toBe(1));
    const body = putBodies[0] as Record<string, unknown>;
    expect(body.menu_mode).toBeUndefined();
    expect(body.menu_scope).toBeUndefined();
    expect(body.capability_packs).toBeUndefined();
    expect(body.features).toEqual(["forge.module.distribution"]);
    expect(body.capability_menu_ids).toEqual(
      expect.arrayContaining(["mall.orders", "biz.distribution"]),
    );
    expect(body.capability_menu_ids).not.toEqual(
      expect.arrayContaining(["system.users"]),
    );
  });
});
