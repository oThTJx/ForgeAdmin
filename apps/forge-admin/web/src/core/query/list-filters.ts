import type { ColumnDef } from "@/core/resources/resource-registry";

export type ListFilterValues = Record<string, string | number | boolean>;

function scalarValue(value: unknown): string | number | boolean | undefined {
  if (typeof value === "string") {
    const trimmed = value.trim();
    return trimmed ? trimmed : undefined;
  }
  if (typeof value === "number" || typeof value === "boolean") return value;
  return undefined;
}

export function listFilterValues(
  columns: ColumnDef[],
  params: Record<string, unknown>,
): ListFilterValues {
  const filters: ListFilterValues = {};
  for (const column of columns) {
    const value = scalarValue(params[column.key]);
    if (value !== undefined) filters[column.key] = value;
  }
  return filters;
}

export function listRequestFilters(
  columns: ColumnDef[],
  filters: ListFilterValues,
): ListFilterValues {
  const out: ListFilterValues = {};
  for (const column of columns) {
    const value = filters[column.key];
    if (value === undefined) continue;
    const key =
      column.editor?.type === "text" || column.editor?.type === "textarea"
        ? `${column.key}_contains`
        : column.key;
    out[key] = value;
  }
  return out;
}

