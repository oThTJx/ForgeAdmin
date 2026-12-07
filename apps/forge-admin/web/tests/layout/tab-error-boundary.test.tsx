import { render, screen } from "@testing-library/react";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { I18nextProvider } from "react-i18next";
import i18n from "../../src/i18n";
import { TabErrorBoundary } from "../../src/layout/TabErrorBoundary";

function Explode(): never {
  throw new Error("page crashed");
}

function Stable() {
  return <div>page content</div>;
}

describe("TabErrorBoundary", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  it("contains a page crash inside the tab and offers a retry", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const onRetry = vi.fn();
    render(
      <I18nextProvider i18n={i18n}>
        <TabErrorBoundary resetKey="orders:0" onRetry={onRetry}>
          <Explode />
        </TabErrorBoundary>
      </I18nextProvider>,
    );

    expect(screen.getByRole("alert")).toBeTruthy();
    screen.getByRole("button", { name: "Retry" }).click();
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("recovers when the reset key changes after a remount", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { rerender } = render(
      <I18nextProvider i18n={i18n}>
        <TabErrorBoundary resetKey="orders:0">
          <Explode />
        </TabErrorBoundary>
      </I18nextProvider>,
    );

    rerender(
      <I18nextProvider i18n={i18n}>
        <TabErrorBoundary resetKey="orders:1">
          <Stable />
        </TabErrorBoundary>
      </I18nextProvider>,
    );

    expect(screen.getByText("page content")).toBeTruthy();
  });
});
