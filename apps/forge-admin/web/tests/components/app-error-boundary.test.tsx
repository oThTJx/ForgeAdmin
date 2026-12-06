import { render, screen } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { AppErrorBoundary } from "../../src/components/AppErrorBoundary";

function BrokenSurface(): never {
  throw new Error("render failed");
}

describe("AppErrorBoundary", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  it("keeps the shell usable when a route render fails", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(
      <I18nextProvider i18n={i18n}>
        <AppErrorBoundary>
          <BrokenSurface />
        </AppErrorBoundary>
      </I18nextProvider>,
    );

    expect(screen.getByRole("heading", { name: "This page could not be displayed" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reload page" })).toBeTruthy();
  });
});
