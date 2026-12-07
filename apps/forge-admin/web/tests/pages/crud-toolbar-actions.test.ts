import { describe, expect, it, vi } from "vitest";
import { buildCrudOverflowActions } from "../../src/pages/crud/toolbar-actions";

describe("buildCrudOverflowActions", () => {
  it("keeps create primary and folds excel into secondary", () => {
    const actions = buildCrudOverflowActions({
      allowCreate: true,
      allowDelete: true,
      excel: true,
      softDelete: true,
      selectedCount: 0,
      labels: {
        create: "New",
        exportXlsx: "Export",
        importXlsx: "Import",
        recycle: "Recycle",
        batchDelete: "Delete selected",
      },
      onCreate: vi.fn(),
      onExport: vi.fn(),
      onImportClick: vi.fn(),
      onRecycle: vi.fn(),
      onBatchDelete: vi.fn(),
    });

    expect(actions.find((action) => action.key === "create")?.priority).toBe("primary");
    expect(actions.find((action) => action.key === "export")?.priority).toBe("secondary");
    expect(actions.find((action) => action.key === "batch")).toBeUndefined();
  });

  it("promotes batch delete when rows are selected", () => {
    const actions = buildCrudOverflowActions({
      allowCreate: true,
      allowDelete: true,
      excel: false,
      softDelete: false,
      selectedCount: 3,
      labels: {
        create: "New",
        exportXlsx: "Export",
        importXlsx: "Import",
        recycle: "Recycle",
        batchDelete: "Delete selected (3)",
      },
      onCreate: vi.fn(),
      onExport: vi.fn(),
      onImportClick: vi.fn(),
      onRecycle: vi.fn(),
      onBatchDelete: vi.fn(),
    });

    expect(actions.find((action) => action.key === "batch")?.priority).toBe("primary");
    expect(actions.find((action) => action.key === "batch")?.danger).toBe(true);
  });
});
