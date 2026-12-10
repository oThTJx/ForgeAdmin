import { describe, expect, it, vi } from "vitest";
import {
  CRUD_PAGE_SIZE_OPTIONS,
  labeledColumnTitle,
} from "@/core/crud/table";
import type { ColumnDef } from "@/core/resources/resource-registry";
import * as registry from "@/core/resources/resource-registry";

describe("CRUD table helpers", () => {
  it("limits page size options to 10/20/50", () => {
    expect(CRUD_PAGE_SIZE_OPTIONS).toEqual(["10", "20", "50"]);
    expect(CRUD_PAGE_SIZE_OPTIONS).not.toContain("100");
  });

  it("resolves the column label once for title and onCell", () => {
    const spy = vi.spyOn(registry, "columnLabel");
    const column: ColumnDef = { key: "name", labelKey: "users.name" };
    const tr = vi.fn((key: string) => key);

    const { title, onCell } = labeledColumnTitle(column, tr);
    expect(spy).toHaveBeenCalledTimes(1);
    expect(title).toBe("users.name");

    // Per-row cell access must not re-invoke columnLabel.
    for (let i = 0; i < 20; i += 1) {
      expect(onCell()["data-label"]).toBe("users.name");
    }
    expect(spy).toHaveBeenCalledTimes(1);
    spy.mockRestore();
  });
});
