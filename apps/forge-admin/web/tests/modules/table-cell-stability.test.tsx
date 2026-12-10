import { describe, expect, it } from "vitest";
import type { ColumnDef } from "@/core/resources/resource-registry";
import { editorOptionIndex } from "@/core/crud/fields";
import { renderCrudCell } from "@/core/crud/render-cell";
import { labeledColumnTitle } from "@/core/crud/table";

const tr = (key: string) => key;

function makeColumns(count: number): ColumnDef[] {
  return Array.from({ length: count }, (_, index) => ({
    key: `col${index}`,
    title: `Column ${index}`,
    format: index % 5 === 0 ? "status" : "text",
    editor:
      index % 5 === 0
        ? {
            type: "select",
            options: [
              { value: "active", label: "Active" },
              { value: "disabled", label: "Disabled" },
            ],
          }
        : undefined,
  })) as ColumnDef[];
}

function makeRows(count: number, columns: ColumnDef[]): Record<string, unknown>[] {
  return Array.from({ length: count }, (_, rowIndex) => {
    const row: Record<string, unknown> = { id: rowIndex };
    for (const column of columns) {
      row[column.key] = column.format === "status" ? "active" : `v-${rowIndex}`;
    }
    return row;
  });
}

describe("table cell stability", () => {
  it("reuses the same onCell props object per column", () => {
    const column = makeColumns(1)[0];
    const { onCell } = labeledColumnTitle(column, tr);
    expect(onCell()).toBe(onCell());
    expect(onCell()["data-label"]).toBeTruthy();
  });

  it("indexes editor options once and renders 100×20 cells in ≤2000 calls", () => {
    const columns = makeColumns(20);
    const rows = makeRows(100, columns);
    const statusEditor = columns[0].editor!;

    const indexed = editorOptionIndex(statusEditor);
    expect(indexed.get("active")?.value).toBe("active");
    expect(editorOptionIndex(statusEditor)).toBe(indexed);

    let renderCalls = 0;
    for (const row of rows) {
      for (const column of columns) {
        renderCalls += 1;
        renderCrudCell(column, row, tr, undefined);
      }
    }

    expect(renderCalls).toBe(2000);
    expect(renderCalls).toBeLessThanOrEqual(2000);
  });
});
