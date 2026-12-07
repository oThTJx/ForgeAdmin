import type { OverflowAction } from "../../layout/compact";

export function buildCrudOverflowActions(input: {
  allowCreate: boolean;
  allowDelete: boolean;
  excel: boolean;
  softDelete: boolean;
  selectedCount: number;
  labels: {
    create: string;
    exportXlsx: string;
    importXlsx: string;
    recycle: string;
    batchDelete: string;
  };
  onCreate: () => void;
  onExport: () => void;
  onImportClick: () => void;
  onRecycle: () => void;
  onBatchDelete: () => void;
}): OverflowAction[] {
  const actions: OverflowAction[] = [];
  if (input.allowCreate) {
    actions.push({
      key: "create",
      priority: "primary",
      label: input.labels.create,
      onClick: input.onCreate,
    });
  }
  if (input.allowDelete && input.selectedCount > 0) {
    actions.push({
      key: "batch",
      priority: "primary",
      danger: true,
      label: input.labels.batchDelete,
      onClick: input.onBatchDelete,
    });
  }
  if (input.excel) {
    actions.push({
      key: "export",
      priority: "secondary",
      label: input.labels.exportXlsx,
      onClick: input.onExport,
    });
    if (input.allowCreate) {
      actions.push({
        key: "import",
        priority: "secondary",
        label: input.labels.importXlsx,
        onClick: input.onImportClick,
      });
    }
  }
  if (input.softDelete && input.allowDelete) {
    actions.push({
      key: "recycle",
      priority: "secondary",
      label: input.labels.recycle,
      onClick: input.onRecycle,
    });
  }
  return actions;
}
