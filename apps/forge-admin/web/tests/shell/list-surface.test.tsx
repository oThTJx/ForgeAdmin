import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  LIST_SURFACE_ROW_PX,
  ListSurfacePending,
  listSurfaceBodyScrollY,
  listSurfaceEmptyText,
  listSurfaceSlotStyle,
} from "../../src/shell/list-surface";

describe("listSurfaceSlotStyle", () => {
  it("exposes the reserved row count as a CSS variable (capped at page size)", () => {
    expect(listSurfaceSlotStyle(10)).toEqual({ "--fa-table-slot-rows": "10" });
    expect(listSurfaceSlotStyle(20)).toEqual({ "--fa-table-slot-rows": "20" });
    expect(listSurfaceSlotStyle(50)).toEqual({ "--fa-table-slot-rows": "20" });
    expect(listSurfaceSlotStyle(0)).toEqual({ "--fa-table-slot-rows": "1" });
  });
});

describe("listSurfaceBodyScrollY", () => {
  it("matches slot rows times the shared row pixel height", () => {
    expect(listSurfaceBodyScrollY(10)).toBe(10 * LIST_SURFACE_ROW_PX);
    expect(listSurfaceBodyScrollY(50)).toBe(20 * LIST_SURFACE_ROW_PX);
  });
});

describe("ListSurfacePending", () => {
  it("reserves height and paints quiet shimmer rows", () => {
    const { container } = render(<ListSurfacePending rows={8} shimmerCount={4} />);
    const slot = container.firstElementChild as HTMLElement;
    expect(slot.className).toContain("fa-list-surface-pending");
    expect(slot.getAttribute("aria-busy")).toBe("true");
    expect(slot.style.getPropertyValue("--fa-table-slot-rows")).toBe("8");
    expect(slot.querySelectorAll(".fa-list-surface-pending-row")).toHaveLength(4);
  });
});

describe("listSurfaceEmptyText", () => {
  it("prefers pending over empty copy", () => {
    const pending = listSurfaceEmptyText({
      pending: true,
      rows: 5,
      content: <div data-testid="empty">empty</div>,
    });
    const { container, rerender } = render(<>{pending}</>);
    expect(container.querySelector(".fa-list-surface-pending")).toBeTruthy();
    rerender(
      <>
        {listSurfaceEmptyText({
          pending: false,
          content: <div data-testid="empty">empty</div>,
        })}
      </>,
    );
    expect(container.querySelector("[data-testid=empty]")?.textContent).toBe("empty");
  });
});
