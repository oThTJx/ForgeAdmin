import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * Design health baseline (2026-12-10).
 *
 * These are *ratchets*: every number below may go down (as D1–D10 land) but
 * never up. Design gate D9/D10 will tighten them to zero / one; until then
 * this test is what stops the drift from getting worse while the refactor
 * is in flight.
 *
 * Rule used for every count: one per CSS *declaration* (not per value token),
 * across `src/styles/*.css` excluding `tokens.css`. `tokens.css` is the single
 * source of numeric truth, so its literals are never violations.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = path.resolve(HERE, "../..");
const STYLES_DIR = path.join(WEB_ROOT, "src/styles");
const DOC = path.resolve(WEB_ROOT, "../../../docs/superpowers/baselines/2026-12-10-frontend-design-health.md");

const SPACE_SCALE = new Set(["0", "1", "2", "3", "4", "8", "12", "16", "20", "24", "32"]);

function styleSheets(): { name: string; text: string }[] {
  return fs
    .readdirSync(STYLES_DIR)
    .filter((f) => f.endsWith(".css") && f !== "tokens.css")
    .map((name) => ({
      name,
      text: fs.readFileSync(path.join(STYLES_DIR, name), "utf8").replace(/\/\*[\s\S]*?\*\//g, ""),
    }));
}

type Metrics = {
  spacingDeclarations: number;
  offGridSpacingValues: number;
  rawFontSizes: number;
  rawRadii: number;
  colorLiterals: number;
  focusRingVariants: number;
  antVariableUses: number;
  pagesWithoutShell: number;
};

function collectMetrics(): Metrics {
  const sheets = styleSheets();
  let spacingDeclarations = 0;
  let offGridSpacingValues = 0;
  let rawFontSizes = 0;
  let rawRadii = 0;
  let colorLiterals = 0;
  const focusRings = new Set<string>();

  for (const { text } of sheets) {
    for (const m of text.matchAll(/(?:^|[;{])\s*(padding|margin|gap)(?:-[a-z-]+)?\s*:\s*([^;}]+)/g)) {
      const value = m[2];
      if (!/\d+(?:\.\d+)?(?:px|rem)/.test(value)) continue;
      spacingDeclarations += 1;
      for (const n of value.matchAll(/(\d+(?:\.\d+)?)(?:px|rem)/g)) {
        if (!SPACE_SCALE.has(n[1])) offGridSpacingValues += 1;
      }
    }
    for (const m of text.matchAll(/font-size\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-font/.test(m[1])) rawFontSizes += 1;
    }
    for (const m of text.matchAll(/border-radius\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-radius/.test(m[1]) && !/50%/.test(m[1])) rawRadii += 1;
    }
    colorLiterals += (text.match(/#[0-9a-fA-F]{3,8}\b|oklch\(|rgba?\(|hsla?\(/g) ?? []).length;
    for (const m of text.matchAll(/0 0 0 (\d+)px/g)) focusRings.add(`shadow-${m[1]}`);
    for (const m of text.matchAll(/outline(?:-width)?\s*:\s*(\d+)px/g)) focusRings.add(`outline-${m[1]}`);
  }

  const antVariableUses = sheets.reduce(
    (n, s) => n + (s.text.match(/var\(--ant-/g) ?? []).length,
    0,
  );

  const pageFiles = [
    ...walk(path.join(WEB_ROOT, "src/pages")),
    ...walk(path.join(WEB_ROOT, "src/admin/modules")),
    // Modules keep helpers beside pages; only migrated page.tsx counts.
    // Scaffold shells that still re-export @/pages or @/admin are ignored so
    // the metric does not spike mid-move.
    ...walk(path.join(WEB_ROOT, "src/modules")).filter((file) => {
      if (path.basename(file) !== "page.tsx") return false;
      const text = fs.readFileSync(file, "utf8");
      return !/from ["']@\/(pages|admin)\//.test(text);
    }),
  ];
  const pagesWithoutShell = pageFiles.filter(
    (file) => !/AdminPage|AdminState/.test(fs.readFileSync(file, "utf8")),
  ).length;

  return {
    spacingDeclarations,
    offGridSpacingValues,
    rawFontSizes,
    rawRadii,
    colorLiterals,
    focusRingVariants: focusRings.size,
    antVariableUses,
    pagesWithoutShell,
  };
}

function walk(dir: string, acc: string[] = []): string[] {
  if (!fs.existsSync(dir)) return acc;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const target = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(target, acc);
    else if (entry.name.endsWith(".tsx") && !/\.test\./.test(entry.name)) acc.push(target);
  }
  return acc;
}

const BASELINE: Metrics = {
  spacingDeclarations: 211,
  offGridSpacingValues: 87,
  rawFontSizes: 41,
  rawRadii: 9,
  colorLiterals: 13,
  focusRingVariants: 6,
  antVariableUses: 4,
  pagesWithoutShell: 34,
};

describe("design health baseline", () => {
  const metrics = collectMetrics();

  it("keeps the documented baseline file in place", () => {
    expect(fs.existsSync(DOC)).toBe(true);
  });

  it("never regresses token adoption", () => {
    // ratchet: each of these must be <= the recorded baseline
    for (const key of Object.keys(BASELINE) as (keyof Metrics)[]) {
      expect({ metric: key, value: metrics[key] }).toEqual({
        metric: key,
        value: expect.any(Number),
      });
      expect(metrics[key], `${key} regressed`).toBeLessThanOrEqual(BASELINE[key]);
    }
  });

  it("documents the two worst offenders so fixing them is measurable", () => {
    const shell = fs.readFileSync(path.join(STYLES_DIR, "shell.css"), "utf8");
    const dashboard = fs.readFileSync(path.join(STYLES_DIR, "dashboard.css"), "utf8");
    // these two files are the lowest-adoption, highest-traffic surfaces
    expect(shell.length).toBeGreaterThan(20_000);
    expect(dashboard.length).toBeGreaterThan(10_000);
  });
});