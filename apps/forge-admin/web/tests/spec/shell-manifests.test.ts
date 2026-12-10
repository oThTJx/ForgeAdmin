import { readFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { ADMIN_SCHEMA_CHECKSUM } from "@/spec";
import {
  componentPreloaders,
  componentRegistry,
} from "@/runtime/registry";

const WEB_ROOT = resolve(import.meta.dirname, "../..");

describe("shell manifest", () => {
  it("forge-admin-web exports ShellManifest wired to schema checksum", () => {
    const manifestPath = resolve(WEB_ROOT, "src/runtime/manifest.ts");
    expect(existsSync(manifestPath)).toBe(true);
    const source = readFileSync(manifestPath, "utf8");
    expect(source).toContain("export type ShellManifest");
    expect(source).toContain("schemaChecksum");
    expect(source).toContain("componentKeys");
    expect(source).toContain('from "@/spec/checksum"');
    expect(source).toContain('name: "forge-admin-web"');
    expect(source).toContain("ADMIN_SCHEMA_CHECKSUM");
    expect(ADMIN_SCHEMA_CHECKSUM.length).toBeGreaterThan(0);
  });

  it("registers the knowledge-base page exposed by the host menu", () => {
    expect(typeof componentRegistry["ops.kb"]).toBe("function");
    expect(typeof componentPreloaders["ops.kb"]).toBe("function");
  });
});
