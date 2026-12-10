import type { ReactNode } from "react";

/** Compatible with `@/ui/compact` OverflowAction without importing ui into core. */
export type CrudOverflowAction = {
  key: string;
  priority: "primary" | "secondary" | "tertiary";
  label: ReactNode;
  icon?: ReactNode;
  danger?: boolean;
  disabled?: boolean;
  onClick?: () => void;
  node?: ReactNode;
};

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
}): CrudOverflowAction[] {
  const actions: CrudOverflowAction[] = [];
  if (input.allowCreate) {
    actions.push({
      key: "create",
      priority: "primary",
      label: input.labels.create,
      onClick: input.onCreate,
    });
  }
  if (input.allowDelete && input.selectedCount > 0) {
    // Destructive stays secondary: create remains the sole primary CTA.
    // ActionOverflow also refuses to paint danger as type="primary".
    actions.push({
      key: "batch",
      priority: "secondary",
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
