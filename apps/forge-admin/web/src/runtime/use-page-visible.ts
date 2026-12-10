import { useEffect, useState } from "react";
import { useTabActive } from "@/runtime/tab-context";

export function useDocumentVisible(): boolean {
  const [visible, setVisible] = useState(
    () => typeof document === "undefined" || document.visibilityState !== "hidden",
  );

  useEffect(() => {
    const onChange = () => setVisible(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", onChange);
    return () => document.removeEventListener("visibilitychange", onChange);
  }, []);

  return visible;
}

/** A keep-alive page is visible only while its tab is active and the document is foregrounded. */
export function usePageVisible(): boolean {
  const tabActive = useTabActive();
  const documentVisible = useDocumentVisible();
  return tabActive && documentVisible;
}
