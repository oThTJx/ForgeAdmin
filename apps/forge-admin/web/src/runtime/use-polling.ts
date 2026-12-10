import { useEffect, useRef } from "react";

/**
 * Repeats `task` every `intervalMs` while `enabled`.
 * The timer survives callback identity changes; disable it for hidden tabs and
 * backgrounded documents instead of clearing state on every render.
 */
export function usePolling(task: () => void, intervalMs: number, enabled: boolean): void {
  const latest = useRef(task);

  useEffect(() => {
    latest.current = task;
  }, [task]);

  useEffect(() => {
    if (!enabled) return;
    const timer = window.setInterval(() => latest.current(), intervalMs);
    return () => window.clearInterval(timer);
  }, [enabled, intervalMs]);
}
