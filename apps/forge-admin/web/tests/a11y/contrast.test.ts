import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  contrastRatio,
  ensureControlPair,
  ensureContrast,
  readableForeground,
} from "../../src/styles/theme-color";

function cssToken(name: string): string {
  const css = fs.readFileSync(
    path.resolve(process.cwd(), "src/styles/tokens.css"),
    "utf8",
  );
  const match = css.match(
    new RegExp(`${name}:\\s*((?:#[0-9a-fA-F]{6})|(?:oklch\\([^)]*\\)))`),
  );
  if (!match) throw new Error(`missing CSS token ${name}`);
  return match[1];
}

describe("theme contrast", () => {
  it("keeps the default brand readable on the default light canvas", () => {
    const brand = cssToken("--fa-brand");
    const canvas = cssToken("--fa-canvas");
    expect(contrastRatio(ensureContrast(brand, canvas), canvas)).toBeGreaterThanOrEqual(4.5);
  });

  it("adjusts unsafe custom colors until normal text reaches AA", () => {
    const adjusted = ensureContrast("#4f6bff", "#f5f6f8");
    expect(contrastRatio(adjusted, "#f5f6f8")).toBeGreaterThanOrEqual(4.5);
  });

  it("chooses a readable foreground for colored primary buttons", () => {
    expect(readableForeground("#ffd400")).toBe("#202529");
    expect(contrastRatio(readableForeground("#ffd400"), "#ffd400")).toBeGreaterThanOrEqual(4.5);
  });

  it("also adapts the accent for dark surfaces", () => {
    const accent = ensureContrast("#3d55e0", "#15181e");
    expect(contrastRatio(accent, "#15181e")).toBeGreaterThanOrEqual(4.5);
  });

  it("keeps primary control text readable even when neither default foreground passes", () => {
    const pair = ensureControlPair("#b06645");
    expect(contrastRatio(pair.foreground, pair.background)).toBeGreaterThanOrEqual(4.5);
  });
});
