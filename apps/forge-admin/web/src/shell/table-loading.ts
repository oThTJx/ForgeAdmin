import type { SpinProps } from "antd";

/** Delay before the table spin paints — skips the flash when the API is fast. */
export const TABLE_LOADING_DELAY_MS = 150;

/**
 * Table/ProTable `loading` value that avoids empty→spin→rows flicker on cold opens.
 * With rows already on screen, never overlay a spinner (SWR / silent refresh).
 */
export function tableLoading(
  loading: boolean,
  hasRows: boolean,
): boolean | SpinProps {
  if (!loading || hasRows) return false;
  return { spinning: true, delay: TABLE_LOADING_DELAY_MS };
}
