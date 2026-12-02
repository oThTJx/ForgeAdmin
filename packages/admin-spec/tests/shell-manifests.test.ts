import { readFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { ADMIN_SCHEMA_CHECKSUM } from "../src/index";

const ROOT = resolve(import.meta.dirname, "../../..");

const SHELLS = [
  {
    name: "forge-admin-web",
    dir: "apps/forge-admin/web",
  },
  {
    name: "forge-admin-web-shadcn",
    dir: "apps/forge-admin/web-shadcn",
  },
  {
    name: "forge-admin-web-tailadmin",
    dir: "apps/forge-admin/web-tailadmin",
  },
  {
    name: "forge-admin-web-vben",
    dir: "apps/forge-admin/web-vben",
  },
  {
    name: "forge-admin-web-soybean",
    dir: "apps/forge-admin/web-soybean",
  },
] as const;

describe("shell manifests", () => {
  for (const shell of SHELLS) {
    it(`${shell.name} exports ShellManifest wired to schema checksum`, () => {
      const manifestPath = resolve(ROOT, shell.dir, "src/shell/manifest.ts");
      expect(existsSync(manifestPath)).toBe(true);
      const source = readFileSync(manifestPath, "utf8");
      expect(source).toContain("export type ShellManifest");
      expect(source).toContain("schemaChecksum");
      expect(source).toContain("componentKeys");
      expect(source).toContain('from "@forge/admin-spec"');
      expect(source).toContain(`name: "${shell.name}"`);
      expect(source).toContain("ADMIN_SCHEMA_CHECKSUM");
      expect(ADMIN_SCHEMA_CHECKSUM.length).toBeGreaterThan(0);
    });
  }
});
