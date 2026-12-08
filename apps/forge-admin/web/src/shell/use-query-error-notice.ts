import { useEffect, useRef } from "react";

export function useQueryErrorNotice(
  error: unknown,
  notify: (message: string) => void,
) {
  const lastError = useRef<unknown>(null);

  useEffect(() => {
    if (!error || error === lastError.current) return;
    lastError.current = error;
    notify(error instanceof Error ? error.message : String(error));
  }, [error, notify]);
}
