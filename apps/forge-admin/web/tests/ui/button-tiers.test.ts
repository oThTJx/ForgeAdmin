import { describe, expect, it } from "vitest";
import { buildCrudOverflowActions } from "@/core/crud/toolbar-actions";
import { overflowButtonType } from "@/ui/compact/ActionOverflow";

describe("button tiers", () => {
  it("keeps create as the only primary overflow action", () => {
    const actions = buildCrudOverflowActions({
      allowCreate: true,
      allowDelete: true,
      excel: false,
      softDelete: false,
      selectedCount: 3,
      labels: {
        create: "Create",
        exportXlsx: "Export",
        importXlsx: "Import",
        recycle: "Recycle",
        batchDelete: "Delete",
      },
      onCreate: () => undefined,
      onExport: () => undefined,
      onImportClick: () => undefined,
      onRecycle: () => undefined,
      onBatchDelete: () => undefined,
    });

    expect(actions.filter((action) => action.priority === "primary").map((a) => a.key)).toEqual([
      "create",
    ]);
    expect(actions.find((action) => action.key === "batch")).toMatchObject({
      priority: "secondary",
      danger: true,
    });
  });

  it("never paints danger actions as primary fills", () => {
    expect(overflowButtonType({ priority: "primary", danger: true })).toBe("default");
    expect(overflowButtonType({ priority: "primary" })).toBe("primary");
    expect(overflowButtonType({ priority: "secondary", danger: true })).toBe("default");
  });
});
