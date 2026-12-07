import { cleanup, render, screen } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import i18n from "../../src/i18n";
import { PageSkeleton, TableSkeleton, type PageArchetype } from "../../src/components/skeletons";

const LAYOUTS: PageArchetype[] = ["table", "dashboard", "settings", "chat", "form"];

describe("skeletons", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  afterEach(() => {
    cleanup();
  });

  it.each(LAYOUTS)("renders a %s page placeholder without a blocking spinner", (layout) => {
    const { container } = render(
      <I18nextProvider i18n={i18n}>
        <PageSkeleton layout={layout} />
      </I18nextProvider>,
    );

    expect(screen.getByRole("status", { name: "Loading page…" })).toBeTruthy();
    expect(container.querySelector(".ant-spin")).toBeNull();
    expect(container.querySelectorAll(".fa-sk-line, .fa-sk-block").length).toBeGreaterThan(0);
  });

  it("renders table skeleton rows for data-region first loads", () => {
    const { container } = render(
      <I18nextProvider i18n={i18n}>
        <TableSkeleton rows={6} columns={4} />
      </I18nextProvider>,
    );

    const rows = container.querySelectorAll(".fa-sk-table-row");
    expect(rows).toHaveLength(6);
    expect(rows[0].querySelectorAll(".fa-sk-block")).toHaveLength(4);
  });
});
