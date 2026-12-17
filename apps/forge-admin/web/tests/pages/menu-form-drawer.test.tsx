import { cleanup, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { menuDefaults } from "@/core/menu/model";
import i18n from "@/core/i18n";
import { MenuFormDrawer } from "../../src/modules/console/menus/MenuFormDrawer";

vi.mock("../../src/modules/console/menus/use-menus-admin", () => ({
  useMenuMutations: () => ({
    save: { mutateAsync: vi.fn(), isPending: false },
  }),
}));

describe("MenuFormDrawer", () => {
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

  it("exposes badge and query parameter configuration", () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MenuFormDrawer
              open
              rows={[]}
              editing={null}
              onClose={vi.fn()}
            />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    // Optional fields carry the shared "(optional)" marker, so match the label
    // by prefix rather than by exact text.
    expect(screen.getByLabelText(/^Badge dot/)).toBeTruthy();
    expect(screen.getByLabelText(/^Badge text/)).toBeTruthy();
    expect(screen.getByText("Query parameters")).toBeTruthy();
    expect(screen.getByText("Add query parameter")).toBeTruthy();
  });

  it("only exposes controls that apply to a directory", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MenuFormDrawer
              open
              rows={[]}
              editing={menuDefaults({
                id: "dir",
                title: "Directory",
                menu_type: "dir",
                sort: 0,
              })}
              onClose={vi.fn()}
            />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    expect(await screen.findByText("Always show directory")).toBeTruthy();
    expect(screen.queryByText("Keep alive")).toBeNull();
    expect(screen.queryByText("Fixed tab")).toBeNull();
    expect(screen.queryByText("Hide tab")).toBeNull();
    expect(screen.queryByText("Active path")).toBeNull();
    expect(screen.queryByText("Query parameters")).toBeNull();
  });
});
