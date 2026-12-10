import { describe, expect, it } from "vitest";

import type { PageArchetype, PageMeta } from "@/core/page-meta";
import { PAGE_ARCHETYPES, pageArchetype } from "@/runtime/page-archetypes";

/**
 * `PageMeta` is the contract a page module exposes to the registry: what it is
 * and how to load it, with no UI imports. `PageArchetype` lives in core so both
 * the skeleton (ui) and the archetype table (runtime) can name it without
 * depending on each other.
 */
const ARCHETYPES: PageArchetype[] = ["dashboard", "table", "form", "settings", "chat"];

describe("page meta", () => {
  it("only uses archetypes the core type declares", () => {
    for (const value of Object.values(PAGE_ARCHETYPES)) {
      expect(ARCHETYPES).toContain(value);
    }
  });

  it("falls back to the table archetype for unknown keys", () => {
    expect(pageArchetype("nope.not.a.real.key")).toBe("table");
  });

  it("describes a page without importing its component", async () => {
    const meta: PageMeta = {
      key: "system.users",
      archetype: "table",
      load: async () => ({ default: () => null }),
    };
    expect(meta.key).toBe("system.users");
    expect(typeof (await meta.load()).default).toBe("function");
  });
});