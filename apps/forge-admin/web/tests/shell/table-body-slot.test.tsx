import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { TableBodyPending, tableBodySlotStyle } from "../../src/shell/table-body-slot";

describe("tableBodySlotStyle (compat re-export)", () => {
  it("exposes the reserved row count as a CSS variable", () => {
    expect(tableBodySlotStyle(10)).toEqual({ "--fa-table-slot-rows": "10" });
    expect(tableBodySlotStyle(20)).toEqual({ "--fa-table-slot-rows": "20" });
    expect(tableBodySlotStyle(50)).toEqual({ "--fa-table-slot-rows": "20" });
    expect(tableBodySlotStyle(0)).toEqual({ "--fa-table-slot-rows": "1" });
  });
});

describe("TableBodyPending (compat re-export)", () => {
  it("renders the shared list-surface pending shimmer", () => {
    const { container } = render(<TableBodyPending rows={8} shimmerCount={4} />);
    const slot = container.firstElementChild as HTMLElement;
    expect(slot.className).toContain("fa-list-surface-pending");
    expect(slot.getAttribute("aria-busy")).toBe("true");
    expect(slot.style.getPropertyValue("--fa-table-slot-rows")).toBe("8");
    expect(slot.querySelectorAll(".fa-list-surface-pending-row")).toHaveLength(4);
  });
});
