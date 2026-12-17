import { describe, expect, it } from "vitest";
import { BUNDLED_PAGES } from "@/runtime/bundled-pages";
import { ACTIVE_COMPONENT_KEYS } from "@/spec/active-keys";

describe("bundled-pages", () => {
  it("contains exactly the active keys", () => {
    expect(Object.keys(BUNDLED_PAGES).sort()).toEqual([...ACTIVE_COMPONENT_KEYS].sort());
  });
  it("every entry exposes a load function", () => {
    for (const meta of Object.values(BUNDLED_PAGES)) {
      expect(typeof meta.load).toBe("function");
    }
  });
});
