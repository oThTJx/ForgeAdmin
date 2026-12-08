import { describe, expect, it } from "vitest";
import { componentRegistry } from "../../src/registry";
import { PAGE_ARCHETYPES, pageArchetype } from "../../src/shell/page-archetypes";

describe("page-archetypes", () => {
  it("classifies every registered page explicitly", () => {
    const missing = Object.keys(componentRegistry).filter(
      (key) => !(key in PAGE_ARCHETYPES),
    );
    expect(missing).toEqual([]);
  });

  it("resolves registered archetypes and falls back to the table layout", () => {
    expect(pageArchetype("dashboard")).toBe("dashboard");
    expect(pageArchetype("ops.assistant")).toBe("chat");
    expect(pageArchetype("ops.kb")).toBe("table");
    expect(pageArchetype("profile")).toBe("form");
    expect(pageArchetype("system.infra.mail")).toBe("settings");
    expect(pageArchetype("unknown.page")).toBe("table");
  });
});
