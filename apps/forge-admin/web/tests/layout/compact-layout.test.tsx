import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useCompactLayout } from "../../src/layout/compact/useCompactLayout";

type Listener = (event: MediaQueryListEvent) => void;

function stubMatchMedia(initialMatches: boolean) {
  let matches = initialMatches;
  const listeners = new Set<Listener>();
  const mql = {
    get matches() {
      return matches;
    },
    media: "(max-width: 768px)",
    onchange: null,
    addEventListener: (_: string, listener: Listener) => {
      listeners.add(listener);
    },
    removeEventListener: (_: string, listener: Listener) => {
      listeners.delete(listener);
    },
    addListener: (listener: Listener) => {
      listeners.add(listener);
    },
    removeListener: (listener: Listener) => {
      listeners.delete(listener);
    },
    dispatchEvent: () => false,
  };
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    configurable: true,
    value: (query: string) => {
      expect(query).toContain("768");
      return mql;
    },
  });
  return {
    setMatches(next: boolean) {
      matches = next;
      const event = { matches: next } as MediaQueryListEvent;
      listeners.forEach((listener) => listener(event));
    },
  };
}

describe("useCompactLayout", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("is compact at mobile width and updates on change", () => {
    const media = stubMatchMedia(true);
    const hook = renderHook(() => useCompactLayout());
    expect(hook.result.current.compact).toBe(true);

    act(() => media.setMatches(false));
    expect(hook.result.current.compact).toBe(false);
  });
});
