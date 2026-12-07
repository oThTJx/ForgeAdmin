import { useEffect, useState } from "react";

const QUERY = "(max-width: 768px)";

export function useCompactLayout(): { compact: boolean } {
  const [compact, setCompact] = useState(() =>
    typeof window !== "undefined" ? window.matchMedia(QUERY).matches : false,
  );

  useEffect(() => {
    const mql = window.matchMedia(QUERY);
    const onChange = (event: MediaQueryListEvent) => setCompact(event.matches);
    setCompact(mql.matches);
    mql.addEventListener("change", onChange);
    return () => mql.removeEventListener("change", onChange);
  }, []);

  return { compact };
}
