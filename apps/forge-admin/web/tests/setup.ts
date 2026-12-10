import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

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