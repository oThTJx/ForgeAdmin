import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * One focus ring.
 *
 * DESIGN.md promises a single visible 2px primary focus indicator. Before this
 * test the app shipped six variations (1/2/3/4px shadows plus 1px/2px outlines),
 * so keyboard users could not learn what "focused" looks like.
 *
 * Decorative rings (active swatches, signal dots, logo outline) are NOT focus
 * indicators and are out of scope here.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const STYLES = path.resolve(HERE, "../../src/styles");

type Rule = { file: string; selector: string; body: string };

function rules(): Rule[] {
  const out: Rule[] = [];
  for (const file of fs.readdirSync(STYLES).filter((f) => f.endsWith(".css"))) {
    const css = fs.readFileSync(path.join(STYLES, file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const selector = m[1].trim().split("\n").pop()!.trim();
      out.push({ file, selector, body: m[2] });
    }
  }
  return out;
}

function focusRules(): Rule[] {
  return rules().filter((r) => /:focus/.test(r.selector));
}

describe("focus ring", () => {
  it("declares the ring tokens", () => {
    const tokens = fs.readFileSync(path.join(STYLES, "tokens.css"), "utf8");
    expect(tokens).toMatch(/--fa-focus-ring:\s*0 0 0 2px/);
    expect(tokens).toMatch(/--fa-focus-outline:\s*2px solid/);
  });

  it("draws every focus indicator with the ring token", () => {
    const offenders = focusRules()
      .filter((r) => /(box-shadow|outline)\s*:/.test(r.body))
      .filter((r) => !/var\(--fa-focus-/.test(r.body))
      .map((r) => `${r.file} { ${r.selector} }`);
    expect(offenders).toEqual([]);
  });

  it("never uses a width other than 2px for a focus indicator", () => {
    // an inset ring is a control separator, not the focus indicator; drop them
    const offenders = focusRules()
      .map((r) => ({ ...r, body: r.body.replace(/[^;{}]*inset[^;{}]*;/g, "") }))
      .filter((r) => /0 0 0 (?:1|3|4|5|6)px/.test(r.body) || /outline:\s*(?:1|3|4)px/.test(r.body))
      .map((r) => `${r.file} { ${r.selector} }`);
    expect(offenders).toEqual([]);
  });

  it("still has focus rules that actually draw something", () => {
    expect(focusRules().filter((r) => /var\(--fa-focus-/.test(r.body)).length).toBeGreaterThanOrEqual(3);
  });
});