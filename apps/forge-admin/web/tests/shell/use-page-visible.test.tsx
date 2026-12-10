import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { ReactNode } from "react";
import { TabActiveContext } from "@/runtime/tab-context";
import { usePageVisible } from "../../src/shell/use-page-visible";

function wrapperFor(active: boolean) {
  return ({ children }: { children: ReactNode }) => (
    <TabActiveContext.Provider value={active}>{children}</TabActiveContext.Provider>
  );
}

function setDocumentVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    get: () => state,
  });
  document.dispatchEvent(new Event("visibilitychange"));
}

describe("usePageVisible", () => {
  afterEach(() => {
    setDocumentVisibility("visible");
  });

  it("is only visible when the tab is active and the document is visible", () => {
    const active = renderHook(() => usePageVisible(), {
      wrapper: wrapperFor(true),
    });
    expect(active.result.current).toBe(true);

    act(() => setDocumentVisibility("hidden"));
    expect(active.result.current).toBe(false);

    act(() => setDocumentVisibility("visible"));
    expect(active.result.current).toBe(true);
  });

  it("stays hidden while the keep-alive tab is inactive", () => {
    const hiddenTab = renderHook(() => usePageVisible(), {
      wrapper: wrapperFor(false),
    });
    expect(hiddenTab.result.current).toBe(false);
  });
});
