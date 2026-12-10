import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * Dark-mode safety.
 *
 * The shell ships a single dark source of truth (`tokens.css` + AntD
 * `darkAlgorithm`). Any literal colour or `--ant-*` fallback in another
 * stylesheet bypasses it and stays light-only — which is what these tests
 * exist to prevent.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const STYLES = path.resolve(HERE, "../../src/styles");

function read(name: string): string {
  return fs.readFileSync(path.join(STYLES, name), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
}

function sheets(): { name: string; text: string }[] {
  return fs
    .readdirSync(STYLES)
    .filter((f) => f.endsWith(".css") && f !== "tokens.css")
    .map((name) => ({ name, text: read(name) }));
}

describe("dark mode tokens", () => {
  it("does not use --ant-* variables, which are not real AntD tokens", () => {
    const offenders = sheets()
      .filter((s) => /var\(--ant-/.test(s.text))
      .map((s) => s.name);
    expect(offenders).toEqual([]);
  });

  it("does not paint the iframe frame pure white", () => {
    const shell = read("shell.css");
    const block = shell.match(/\.fa-iframe-frame\s*\{([^}]*)\}/);
    expect(block, ".fa-iframe-frame must exist").not.toBeNull();
    expect(block![1]).not.toMatch(/#fff(?:fff)?\b/i);
    expect(block![1]).toMatch(/background:\s*var\(--fa-/);
  });

  it("declares the warning colour in both themes", () => {
    const tokens = read("tokens.css");
    const declarations = tokens.match(/--fa-warn:\s*[^;]+;/g) ?? [];
    expect(declarations.length, "--fa-warn must be declared for light and dark").toBeGreaterThanOrEqual(2);
    expect(tokens).toMatch(/--fa-warn-fg:\s*[^;]+;/);
  });

  it("uses the warning token instead of hard-coded oklch yellows", () => {
    const integrations = read("integrations.css");
    expect(integrations).not.toMatch(/oklch\(70% 0\.13 75\)/);
    expect(integrations).not.toMatch(/oklch\(75% 0\.14 75\)/);
    expect(integrations).not.toMatch(/oklch\(50% 0\.12 65\)/);
    expect(integrations).toMatch(/var\(--fa-warn/);
  });
});