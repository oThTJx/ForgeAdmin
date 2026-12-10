import type { TdHTMLAttributes } from "react";

/** Supplies the field label used by `.fa-responsive-table` card rows. */
export function responsiveTableCell(label: string) {
  const cellProps = {
    "data-label": label,
  } as TdHTMLAttributes<HTMLTableCellElement>;
  return () => cellProps;
}
