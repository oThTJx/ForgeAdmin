import { describe, expect, it } from "vitest";

import type { PageMeta } from "@/core/page-meta";
import { buildPages } from "@/runtime/registry";

/**
 * The registry stopped being a generated list of imports. It now discovers
 * every page module with `import.meta.glob` and filters them by the keys the
 * current schema activates — so adding a page is a directory, not a table edit.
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

describe("buildPages", () => {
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
  it("discovers all page modules and activates the profile's keys", async () => {
    const registry = await import("@/runtime/registry");
    expect(registry.declared.size).toBe(50);
    expect(registry.pages.size).toBeGreaterThanOrEqual(40);
    expect(registry.pages.size).toBeLessThanOrEqual(registry.declared.size);
  });

  it("exposes lazy components and preloaders for every active key", async () => {
    const registry = await import("@/runtime/registry");
    for (const key of registry.pages.keys()) {
      expect(typeof registry.componentRegistry[key]).not.toBe("undefined");
      expect(typeof registry.componentPreloaders[key]).toBe("function");
    }
  });
});
