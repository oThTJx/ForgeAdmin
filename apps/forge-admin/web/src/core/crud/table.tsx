import type { ReactNode } from "react";

/**
 * Thin marker for the CRUD table surface. ProTable assembly still lives in
 * `CrudPage` until Task 26 lifts toolbar/drawer/detail; pages can wrap their
 * table body here without inventing a second table stack.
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
