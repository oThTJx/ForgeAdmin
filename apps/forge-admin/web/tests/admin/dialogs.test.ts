import { describe, expect, it } from "vitest";
import { isWideFormEditor } from "@/core/platform/dialogs";
import { type ColumnDef, type EditorType } from "@/core/resources/resource-registry";

function column(type: EditorType): ColumnDef {
  return { key: type, editor: { type } };
}

describe("isWideFormEditor", () => {
  it("spans tree, permission, and textarea editors across the form row", () => {
    expect(isWideFormEditor(column("permissionTree"))).toBe(true);
    expect(isWideFormEditor(column("dataScope"))).toBe(true);
    expect(isWideFormEditor(column("textarea"))).toBe(true);
  });

  it("keeps single-line editors in one grid column", () => {
    expect(isWideFormEditor(column("text"))).toBe(false);
    expect(isWideFormEditor(column("select"))).toBe(false);
  });
});
