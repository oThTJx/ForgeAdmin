import type {
  ColumnDef,
  CrudResource,
} from "@/core/resources/resource-registry";
import {
  columnLabel,
  defaultVisibleColumns,
  filterableColumns,
  formColumns,
  tableColumns,
} from "@/core/resources/resource-registry";

export type { ColumnDef };

/** Visible table columns for a resource (respects `hideInTable`). */
export function crudTableColumns(resource: CrudResource): ColumnDef[] {
  return tableColumns(resource);
}

/** Columns that may appear in the list filter form. */
export function crudFilterColumns(resource: CrudResource): ColumnDef[] {
  return filterableColumns(resource);
}

/** Form editor columns for create/edit drawers. */
export function crudFormColumns(
  resource: CrudResource,
  mode: "create" | "edit",
): ColumnDef[] {
  return formColumns(resource, mode);
}

/** Default column visibility keys for list-view prefs. */
export function crudDefaultVisible(resource: CrudResource): string[] {
  return defaultVisibleColumns(resource);
}

export { columnLabel, tableColumns, filterableColumns, formColumns, defaultVisibleColumns };
