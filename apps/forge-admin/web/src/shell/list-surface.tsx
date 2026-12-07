import type { CSSProperties, ReactNode } from "react";
import { TABLE_LOADING_DELAY_MS } from "./table-loading";

/** Must match `--fa-table-row-h` in tokens.css. */
export const LIST_SURFACE_ROW_PX = 40;
/** Default reserved body rows when a list page size is unknown. */
export const LIST_SURFACE_SLOT_ROWS = 10;
/**
 * Cap for reserved body rows. Matches the default admin pageSize so
 * pending / empty / partial / full page share one viewport slot.
 */
export const LIST_SURFACE_SLOT_ROWS_MAX = 20;

export function listSurfaceSlotRows(rows: number = LIST_SURFACE_SLOT_ROWS): number {
  return Math.max(1, Math.min(Math.floor(rows), LIST_SURFACE_SLOT_ROWS_MAX));
}

export function listSurfaceSlotStyle(
  rows: number = LIST_SURFACE_SLOT_ROWS,
): CSSProperties {
  return {
    ["--fa-table-slot-rows" as string]: String(listSurfaceSlotRows(rows)),
  };
}

/** Fixed Ant Design `scroll.y` so the tbody height does not jump across states. */
export function listSurfaceBodyScrollY(
  rows: number = LIST_SURFACE_SLOT_ROWS,
): number {
  return listSurfaceSlotRows(rows) * LIST_SURFACE_ROW_PX;
}

/** @deprecated Prefer listSurfaceSlotStyle */
export const tableBodySlotStyle = listSurfaceSlotStyle;
/** @deprecated Prefer LIST_SURFACE_SLOT_ROWS */
export const TABLE_BODY_SLOT_ROWS = LIST_SURFACE_SLOT_ROWS;

type PendingProps = {
  rows?: number;
  /** Visible shimmer bars; keep modest so it does not feel like a second page chrome. */
  shimmerCount?: number;
};

/**
 * First-load placeholder for Table / ProTable / compact lists.
 * Reserves the same body height as a full page of rows and shows a quiet
 * shimmer so the pane never collapses to ~0 or flashes a false empty state.
 */
export function ListSurfacePending({
  rows = LIST_SURFACE_SLOT_ROWS,
  shimmerCount = 6,
}: PendingProps): ReactNode {
  const slotRows = listSurfaceSlotRows(rows);
  const bars = Math.max(3, Math.min(shimmerCount, slotRows));
  return (
    <div
      className="fa-list-surface-pending"
      style={listSurfaceSlotStyle(slotRows)}
      role="status"
      aria-live="polite"
      aria-busy="true"
    >
      <div className="fa-list-surface-pending-stack" aria-hidden>
        {Array.from({ length: bars }, (_, index) => (
          <div
            key={index}
            className="fa-list-surface-pending-row"
            style={{ animationDelay: `${index * 40}ms` }}
          />
        ))}
      </div>
    </div>
  );
}

/** @deprecated Prefer ListSurfacePending */
export function TableBodyPending(props: PendingProps): ReactNode {
  return <ListSurfacePending {...props} />;
}

export function listSurfaceEmptyText(options: {
  pending: boolean;
  rows?: number;
  content: ReactNode;
}): ReactNode {
  if (options.pending) {
    return <ListSurfacePending rows={options.rows} />;
  }
  return options.content;
}

export { TABLE_LOADING_DELAY_MS };
