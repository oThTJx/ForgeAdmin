import { cleanup } from "@testing-library/react";
import { afterEach, beforeAll } from "vitest";

/**
 * Node 22+ exposes a `localStorage` getter that throws / stays undefined unless
 * `--localstorage-file` is set. jsdom's store is on `window`, but bare
 * `localStorage` in modules (e.g. session-hint) resolves to the broken global.
 * Install a Map-backed Storage so auth-hint tests (and production code paths
 * under vitest) behave like a browser.
 */
beforeAll(() => {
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
