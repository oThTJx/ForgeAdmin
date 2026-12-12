import { cleanup, configure } from "@testing-library/react";
import { afterEach, beforeAll } from "vitest";

/**
 * Node 22+ exposes a `localStorage` getter that throws / stays undefined unless
 * `--localstorage-file` is set. jsdom's store is on `window`, but bare
 * `localStorage` in modules (e.g. session-hint) resolves to the broken global.
 * Install a Map-backed Storage so auth-hint tests (and production code paths
 * under vitest) behave like a browser.
 */
beforeAll(() => {
  // React 19 + Testing Library use this flag to suppress the legacy act warning.
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  // Full-suite Windows runs are CPU-bound; keep async queries from racing
  // Ant Design hydration on slower CI workers.
  configure({ asyncUtilTimeout: 5_000 });

  // jsdom implements the one-argument form only. Ant Design calls the
  // pseudo-element form while measuring scrollbars; dropping that argument is
  // safe for layout-independent component tests and keeps stderr actionable.
  if (typeof window !== "undefined" && typeof window.getComputedStyle === "function") {
    const original = window.getComputedStyle.bind(window);
    window.getComputedStyle = ((element: Element) => original(element)) as typeof window.getComputedStyle;
  }

  // jsdom has no layout engine; Ant Design 6 observes sizes for responsive
  // tables, popovers and virtual lists. A no-op observer keeps those effects
  // deterministic without pretending to measure layout.
  if (typeof globalThis.ResizeObserver === "undefined") {
    class TestResizeObserver implements ResizeObserver {
      observe(): void {}
      unobserve(): void {}
      disconnect(): void {}
    }
    Object.defineProperty(globalThis, "ResizeObserver", {
      configurable: true,
      value: TestResizeObserver,
    });
    Object.defineProperty(window, "ResizeObserver", {
      configurable: true,
      value: TestResizeObserver,
    });
  }

  if (typeof globalThis.IntersectionObserver === "undefined") {
    class TestIntersectionObserver implements IntersectionObserver {
      readonly root = null;
      readonly rootMargin = "0px";
      readonly scrollMargin = "0px";
      readonly thresholds = [0];
      disconnect(): void {}
      observe(): void {}
      takeRecords(): IntersectionObserverEntry[] { return []; }
      unobserve(): void {}
    }
    Object.defineProperty(globalThis, "IntersectionObserver", {
      configurable: true,
      value: TestIntersectionObserver,
    });
    Object.defineProperty(window, "IntersectionObserver", {
      configurable: true,
      value: TestIntersectionObserver,
    });
  }

  const store = new Map<string, string>();
  const memory: Storage = {
    get length() {
      return store.size;
    },
    clear() {
      store.clear();
    },
    getItem(key: string) {
      return store.has(key) ? store.get(key)! : null;
    },
    key(index: number) {
      return [...store.keys()][index] ?? null;
    },
    removeItem(key: string) {
      store.delete(key);
    },
    setItem(key: string, value: string) {
      store.set(String(key), String(value));
    },
  };
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    enumerable: true,
    value: memory,
    writable: true,
  });
  if (typeof window !== "undefined") {
    Object.defineProperty(window, "localStorage", {
      configurable: true,
      enumerable: true,
      value: memory,
      writable: true,
    });
  }

  // jsdom's Blob predates `arrayBuffer()`; production code uses the browser
  // method directly, so the test environment supplies the missing primitive.
  if (
    typeof Blob !== "undefined" &&
    typeof Blob.prototype.arrayBuffer !== "function"
  ) {
    Object.defineProperty(Blob.prototype, "arrayBuffer", {
      configurable: true,
      writable: true,
      value(this: Blob) {
        return new Promise<ArrayBuffer>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve(reader.result as ArrayBuffer);
          reader.onerror = () => reject(reader.error);
          reader.readAsArrayBuffer(this);
        });
      },
    });
  }
});

/**
 * Global test teardown.
 *
 * React 19 schedules work through `scheduler`'s `Immediate`, which can still
 * fire after jsdom has been torn down and produces
 * `ReferenceError: window is not defined` — vitest counts that as an unhandled
 * error and exits non-zero even when every test passed.
 *
 * Flushing one macrotask after unmounting lets that pending work run while the
 * environment is still alive. It does not hide real leaks: a component that
 * schedules work far in the future still shows up as a teardown error.
 */
afterEach(async () => {
  cleanup();
  await new Promise((resolve) => setTimeout(resolve, 0));
});
