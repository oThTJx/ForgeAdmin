import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { act } from "react";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { MenuNode } from "@/core/menu/model";
import i18n from "@/core/i18n";
import * as model from "@/modules/system/menus/menu-admin-model";
import { MenuTreeTable } from "@/modules/system/menus/MenuTreeTable";

vi.mock("@/modules/system/menus/use-menus-admin", () => ({
  useMenuMutations: () => ({
    save: { mutateAsync: vi.fn(), isPending: false },
    remove: { mutateAsync: vi.fn(), isPending: false },
    reorder: { mutateAsync: vi.fn(), isPending: false },
  }),
}));

function makeRows(count: number): MenuNode[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `m${index}`,
    parent_id: index > 0 && index % 10 === 0 ? `m${index - 10}` : null,
    title: `Menu ${index}`,
    title_i18n: { "zh-CN": `菜单${index}`, "en-US": `Menu ${index}` },
    menu_type: index % 5 === 0 ? "dir" : "menu",
    path: index % 5 === 0 ? null : `/path/${index}`,
    component_key: index % 5 === 0 ? null : `page.${index}`,
    permission: null,
    icon: "ri:menu-line",
    link_url: null,
    open_style: null,
    enabled: true,
    visible: true,
    keep_alive: true,
    hide_tab: false,
    fixed_tab: false,
    iframe: false,
    badge_dot: false,
    badge_text: null,
    active_path: null,
    sort: index,
    owner_id: null,
  }));
}

describe("MenuTreeTable deferred search", () => {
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
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("filters with the deferred query so fast typing does not filter every key", () => {
    vi.useFakeTimers();
    const spy = vi.spyOn(model, "filterMenuTree");
    const rows = makeRows(300);
    const client = new QueryClient();

    render(
      <I18nextProvider i18n={i18n}>
        <QueryClientProvider client={client}>
          <ConfigProvider>
            <App>
              <MenuTreeTable
                rows={rows}
                onCreate={() => undefined}
                onEdit={() => undefined}
              />
            </App>
          </ConfigProvider>
        </QueryClientProvider>
      </I18nextProvider>,
    );

    spy.mockClear();
    const input = screen.getByPlaceholderText(/search|搜索/i);
    let value = "";
    for (const ch of "menusearch") {
      value += ch;
      fireEvent.change(input, { target: { value } });
    }

    // Debounce window: keystrokes must not each rebuild the forest.
    expect(spy.mock.calls.length).toBe(0);

    act(() => {
      vi.advanceTimersByTime(100);
    });

    expect(spy.mock.calls.length).toBeGreaterThan(0);
    expect(spy.mock.calls.length).toBeLessThanOrEqual(2);
    expect(spy.mock.calls.at(-1)?.[1]).toBe("menusearch");
  });
});
