import type { ReactNode } from "react";

const DEFAULT_PENDING_ROWS = 6;

type PendingProps = {
  /** Number of shaped placeholder rows. */
  rowCount?: number;
};

/**
 * First-load placeholder for Table / ProTable / compact lists.
 * Paints row-shaped placeholders for the first data request. Height is driven
 * by the placeholder rows themselves, never by a fixed table viewport.
 */
export function ListSurfacePending({
  rowCount = DEFAULT_PENDING_ROWS,
}: PendingProps): ReactNode {
  const rows = Math.max(1, Math.floor(rowCount));
  const cells = ["wide", "medium", "short", "medium", "short"] as const;
  return (
    <div
      className="fa-list-surface-pending"
      role="status"
      aria-live="polite"
      aria-busy="true"
    >
      <div className="fa-list-surface-pending-stack" aria-hidden>
        {Array.from({ length: rows }, (_, index) => (
          <div
            key={index}
            className="fa-list-surface-pending-row"
            style={{ ["--fa-sk-delay" as string]: `${index * 40}ms` }}
          >
            {cells.map((cell, cellIndex) => (
              <span
                key={`${cell}-${cellIndex}`}
                className={`fa-list-surface-pending-cell is-${cell}`}
              />
            ))}
          </div>
        ))}
      </div>
    </div>
  );
}
