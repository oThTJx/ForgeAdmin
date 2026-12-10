import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * Token ↔ AntD theme contract.
 *
 * `src/styles/tokens.css` is the single numeric source of truth. The theme in
 * `src/app/main.tsx` may only use numbers that the token file declares — otherwise
 * Ant Design components and hand-written CSS render against two different
 * scales (which is exactly what the 2026-12-10 audit found: radius 5px in CSS
 * vs 4px in every Ant component).
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = path.resolve(HERE, "../..");
const TOKENS = path.join(WEB_ROOT, "src/styles/tokens.css");
const MAIN = path.join(WEB_ROOT, "src/app/main.tsx");

function tokenValue(name: string): number | null {
  const css = fs.readFileSync(TOKENS, "utf8");
  const m = css.match(new RegExp(`${name}\\s*:\\s*([0-9.]+)px`));
  return m ? Number(m[1]) : null;
}

function tokenNumbers(prefix: string): number[] {
  const css = fs.readFileSync(TOKENS, "utf8");
  return [...css.matchAll(new RegExp(`${prefix}[a-z-]*\\s*:\\s*([0-9.]+)px`, "g"))].map((m) =>
    Number(m[1]),
  );
}

function mainSource(): string {
  return fs.readFileSync(MAIN, "utf8");
}

function themeRadiusLiterals(): number[] {
  return [...mainSource().matchAll(/borderRadius(?:LG|SM)?:\s*(\d+)/g)].map((m) => Number(m[1]));
}

function themeControlHeightLiterals(): number[] {
  const values: number[] = [];
  for (const m of mainSource().matchAll(
    /controlHeight(?:LG|SM)?:\s*(?:settings\.compact \? (\d+) : (\d+)|(\d+))/g,
  )) {
    for (const group of [m[1], m[2], m[3]]) {
      if (group !== undefined) values.push(Number(group));
    }
  }
  return values;
}

describe("token / theme contract", () => {
  it("declares the radius scale the theme is allowed to use", () => {
    expect(tokenValue("--fa-radius-xs")).toBe(3);
    expect(tokenValue("--fa-radius-md")).toBe(8);
    expect(tokenValue("--fa-radius-lg")).toBe(12);
    // Ant Design's own default is 4; the CSS side must agree with it.
    expect(tokenValue("--fa-radius-sm")).toBe(4);
  });

  it("declares the control heights the theme is allowed to use", () => {
    expect(tokenValue("--fa-control-h-sm")).toBe(24);
    expect(tokenValue("--fa-control-h-md")).toBe(32);
    expect(tokenValue("--fa-control-h-lg")).toBe(40);
    // compact density is a real mode; it must be a declared value too
    expect(tokenValue("--fa-control-h-compact")).toBe(28);
    expect(tokenValue("--fa-control-h-lg-compact")).toBe(36);
  });

  it("GREEN: every radius literal in main.tsx exists in the token scale", () => {
    const allowed = new Set(tokenNumbers("--fa-radius-"));
    const used = themeRadiusLiterals();
    expect(used.length).toBeGreaterThan(0);
    for (const value of used) {
      expect(allowed.has(value), `radius ${value}px is not a declared token`).toBe(true);
    }
  });

  it("GREEN: every control height literal in main.tsx exists in the token scale", () => {
    const allowed = new Set(tokenNumbers("--fa-control-h-"));
    const used = themeControlHeightLiterals();
    expect(used.length).toBeGreaterThan(0);
    for (const value of used) {
      expect(allowed.has(value), `control height ${value}px is not a declared token`).toBe(true);
    }
  });

  it("keeps the DESIGN.md claim that the large control is 40px", () => {
    const lg = tokenValue("--fa-control-h-lg");
    const used = themeControlHeightLiterals();
    expect(lg).toBe(40);
    expect(used).toContain(40);
  });
});