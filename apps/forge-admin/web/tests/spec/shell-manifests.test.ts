import { readFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { ADMIN_SCHEMA_CHECKSUM } from "@/spec";

const WEB_ROOT = resolve(import.meta.dirname, "../..");

describe("shell manifest", () => {
  it("forge-admin-web exports ShellManifest wired to schema checksum", () => {
    const manifestPath = resolve(WEB_ROOT, "src/shell/manifest.ts");
    expect(existsSync(manifestPath)).toBe(true);
    const source = readFileSync(manifestPath, "utf8");
    expect(source).toContain("export type ShellManifest");
    expect(source).toContain("schemaChecksum");
    expect(source).toContain("componentKeys");
    expect(source).toContain('from "@/spec"');
    expect(source).toContain('name: "forge-admin-web"');
    expect(source).toContain("ADMIN_SCHEMA_CHECKSUM");
    expect(ADMIN_SCHEMA_CHECKSUM.length).toBeGreaterThan(0);
  });
});
