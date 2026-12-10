import type { ColumnDef } from "@/core/resources/resource-registry";

/** Shared overlay widths so every page picks from the same scale. */
export const DIALOG_WIDTHS = {
  settings: 360,
  compactDetail: 420,
  smallModal: 520,
  formModal: 640,
  formDrawer: 560,
  formDrawerWide: 720,
  detailDrawer: 720,
  tableDrawer: 720,
} as const;

/** Editors that need the full form width instead of one grid column. */
export function isWideFormEditor(column: ColumnDef): boolean {
  const type = column.editor?.type;
  return type === "permissionTree" || type === "dataScope" || type === "textarea";
}
