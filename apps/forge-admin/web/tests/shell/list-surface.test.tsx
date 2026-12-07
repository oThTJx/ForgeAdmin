import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  ListSurfacePending,
} from "../../src/shell/list-surface";

describe("ListSurfacePending", () => {
  it("paints adaptive cell-shaped placeholder rows without a fixed slot style", () => {
    const { container } = render(<ListSurfacePending rowCount={4} />);
    const slot = container.firstElementChild as HTMLElement;
    expect(slot.className).toContain("fa-list-surface-pending");
    expect(slot.getAttribute("aria-busy")).toBe("true");
    expect(slot.getAttribute("style")).toBeNull();
    const rows = slot.querySelectorAll(".fa-list-surface-pending-row");
    expect(rows).toHaveLength(4);
    expect(rows[0]?.querySelectorAll(".fa-list-surface-pending-cell")).toHaveLength(5);
  });
});
