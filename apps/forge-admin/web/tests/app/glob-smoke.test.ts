import { describe, expect, it } from "vitest";

/**
 * Smoke test for the Vite pipeline.
 *
 * `vitest.config.ts` now merges `vite.config.ts` instead of restating the alias
 * and plugins. This test fails loudly if that ever stops being true: the suites
 * would otherwise keep passing while quietly running under a different
 * transform than the app.
 */
describe("vite pipeline", () => {
  it("sees the app shell through import.meta.glob", () => {
    const modules = import.meta.glob("../../src/app/*.tsx");
    const paths = Object.keys(modules);
    expect(paths.length).toBeGreaterThan(0);
    expect(paths.some((key) => key.endsWith("main.tsx"))).toBe(true);
  });

  it("runs under the vite transform, not bare node", () => {
    expect(import.meta.env.DEV).toBe(true);
    expect(import.meta.env.MODE).toBe("test");
  });

  it("resolves the @ alias from the shared vite config", async () => {
    const mod = await import("@/app/App");
    expect(typeof mod.default).toBe("function");
  });
});