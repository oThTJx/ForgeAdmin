import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { MenuLeafLabel } from "../../src/layout/AdminLayout";

describe("MenuLeafLabel", () => {
  afterEach(cleanup);

  it("renders text badges before dots and hides them from assistive output", () => {
    const { container, rerender } = render(
      <MenuLeafLabel name="Operations" badgeText="3" badgeDot />,
    );

    expect(screen.getByText("Operations")).toBeTruthy();
    expect(screen.getByText("3").getAttribute("aria-hidden")).toBe("true");
    expect(container.querySelector(".fa-menu-badge-dot")).toBeNull();

    rerender(<MenuLeafLabel name="Operations" badgeDot />);
    expect(container.querySelector(".fa-menu-badge-dot")).not.toBeNull();
  });
});
