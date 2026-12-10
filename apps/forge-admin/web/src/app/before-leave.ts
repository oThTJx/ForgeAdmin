import { useEffect } from "react";

let unsaved = false;

/** Pages with dirty forms call this so a tab close / refresh can warn. */
export function setUnsavedChanges(dirty: boolean) {
  unsaved = dirty;
}

export function hasUnsavedChanges() {
  return unsaved;
}

/**
 * Browser-level stand-in for Refine `UnsavedChangesNotifier`.
 * In-app dirty flows already use antd confirm modals; this covers hard reloads.
 */
export function useBeforeLeave() {
  useEffect(() => {
    const onBeforeUnload = (event: BeforeUnloadEvent) => {
      if (!unsaved) return;
      event.preventDefault();
      event.returnValue = "";
    };
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => window.removeEventListener("beforeunload", onBeforeUnload);
  }, []);
}

export function BeforeLeaveEffect() {
  useBeforeLeave();
  return null;
}
