import type { ReactNode } from "react";
import { columnLabel, type ColumnDef } from "@/core/resources/resource-registry";
import type { Translator } from "@/core/platform/i18n";

/** Allowed ProTable / Pagination page sizes (drop the default 100). */
export const CRUD_PAGE_SIZE_OPTIONS: (string | number)[] = ["10", "20", "50"];

/**
 * Resolve a column title once and reuse it for both the header and the
 * responsive `data-label` cell attribute. Calling `columnLabel` inside
 * `onCell` would re-run per cell × row.
 */
export function labeledColumnTitle(
  column: ColumnDef,
  tr: Translator,
): {
  title: string;
  onCell: () => Record<string, string>;
} {
  const title = columnLabel(column, tr);
  // One shared props object per column — Ant Design calls onCell per cell;
  // allocating a fresh `{ "data-label" }` each time churns GC on wide tables.
  const cellProps: Record<string, string> = { "data-label": title };
  return {
    title,
    onCell: () => cellProps,
  };
}

/**
 * Thin marker for the CRUD table surface. ProTable assembly still lives in
 * `CrudPage`; pages can wrap their table body here without inventing a second
 * table stack.
 */
export function CrudTableShell({
  children,
  className,
}: {
  children: ReactNode;
  className?: string;
}) {
  return (
    <div className={className ? `fa-crud-table ${className}` : "fa-crud-table"}>
      {children}
    </div>
  );
}
