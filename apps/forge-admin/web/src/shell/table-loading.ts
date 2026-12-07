import type { SpinProps } from "antd";

/** Delay before the table spin paints — skips the flash when the API is fast. */
export const TABLE_LOADING_DELAY_MS = 150;

/**
 * Table/ProTable `loading` value with a short delay so fast requests never
 * flash a spinner. Silent refreshes stay visually quiet because the resource
 * hook keeps its public `loading` flag false for them.
 */
export function tableLoading(
  loading: boolean,
  hasPendingSkeleton = false,
): boolean | SpinProps {
  if (!loading || hasPendingSkeleton) return false;
  return { spinning: true, delay: TABLE_LOADING_DELAY_MS };
}
