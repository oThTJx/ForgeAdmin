import { fireEvent, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { SettingsDrawer } from "../../src/layout/SettingsDrawer";
import { ThemeProvider } from "../../src/theme-context";

vi.mock("../../src/layout/compact", () => ({
  useCompactLayout: () => ({ compact: false }),
}));

describe("SettingsDrawer", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  it("separates appearance, layout, and preference decisions", () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <ThemeProvider>
              <SettingsDrawer open onClose={() => undefined} />
            </ThemeProvider>
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    expect(screen.getByRole("tab", { name: /外观/ })).toBeTruthy();
    expect(screen.getByRole("tab", { name: /布局/ })).toBeTruthy();
    expect(screen.getByRole("tab", { name: /偏好/ })).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: /布局/ }));
    expect(screen.getByText(i18n.t("theme.navHint"))).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: /偏好/ }));
    expect(screen.getByText(i18n.t("theme.showTabsHint"))).toBeTruthy();
  });
});
