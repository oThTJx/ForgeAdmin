import { describe, expect, it } from "vitest";

import type { PageMeta } from "@/core/page-meta";
import { buildPages } from "@/runtime/registry";
import { BUNDLED_PAGES } from "@/runtime/bundled-pages";

/**
 * Registry builds from the build-time BUNDLED_PAGES inventory and filters by
 * active keys — so inactive metas never enter the runtime page map.
 */
function fakeModule(key: string): { default: PageMeta } {
  return {
    default: {
      key,
      archetype: "table",
      load: async () => ({ default: () => null }),
    },
  };
}

const fake = {
  a: { default: { key: "a", archetype: "table", load: async () => ({ default: () => null }) } },
  b: { default: { key: "b", archetype: "table", load: async () => ({ default: () => null }) } },
} as never;

describe("buildPages", () => {
  it("filters to active keys only", () => {
    const { pages, declared } = buildPages(fake, ["a"]);
    expect([...pages.keys()]).toEqual(["a"]);
    expect(declared.size).toBe(2);
  });

  it("declares every discovered page but activates only requested keys", () => {
    const discovered = {
      "../modules/a/meta.ts": fakeModule("a"),
      "../modules/b/meta.ts": fakeModule("b"),
    };

    const { declared, pages } = buildPages(discovered, ["a", "not.a.real.key"]);

    expect([...declared.keys()].sort()).toEqual(["a", "b"]);
    expect([...pages.keys()]).toEqual(["a"]);
  });

  it("keeps declaration and activation separate for gated pages", () => {
    const discovered = { "../modules/mall/meta.ts": fakeModule("biz.mall") };

    const inactive = buildPages(discovered, []);
    expect(inactive.declared.size).toBe(1);
    expect(inactive.pages.size).toBe(0);

    const active = buildPages(discovered, ["biz.mall"]);
    expect(active.pages.size).toBe(1);
  });
});

describe("registry module", () => {
  it("activates every key from the bundled-pages inventory", async () => {
    const registry = await import("@/runtime/registry");
    expect(registry.declared.size).toBe(Object.keys(BUNDLED_PAGES).length);
    expect(registry.pages.size).toBe(registry.declared.size);
  });

  it("exposes lazy components and preloaders for every active key", async () => {
    const registry = await import("@/runtime/registry");
    for (const key of registry.pages.keys()) {
      expect(typeof registry.componentRegistry[key]).not.toBe("undefined");
      expect(typeof registry.componentPreloaders[key]).toBe("function");
    }
  });
});
