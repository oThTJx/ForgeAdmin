/**
 * Regression guard for muted-on-background contrast.
 *
 * Measured pairs (WCAG relative luminance) against `styles.css` tokens:
 * - light: `--fa-muted` #526173 on `--fa-bg` #f4f7fb → ~5.89:1
 * - dark:  `--fa-muted` #cbd5e1 on `--fa-bg` #0a0f1a → ~12.90:1
 *
 * Do not change `--fa-muted` without updating these fixtures.
 */

import { describe, expect, it } from "vitest";

function channel(hex: string): [number, number, number] {
  const n = hex.replace("#", "");
  return [
    Number.parseInt(n.slice(0, 2), 16),
    Number.parseInt(n.slice(2, 4), 16),
    Number.parseInt(n.slice(4, 6), 16),
  ];
}

function linearize(c: number): number {
  const s = c / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

function luminance(hex: string): number {
  const [r, g, b] = channel(hex).map(linearize) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrastRatio(fg: string, bg: string): number {
  const a = luminance(fg);
  const b = luminance(bg);
  const lighter = Math.max(a, b);
  const darker = Math.min(a, b);
  return (lighter + 0.05) / (darker + 0.05);
}

describe("muted text contrast", () => {
  it("keeps light and dark muted ≥ 4.5:1 against background", () => {
    const light = contrastRatio("#526173", "#f4f7fb");
    const dark = contrastRatio("#cbd5e1", "#0a0f1a");

    expect(light).toBeGreaterThanOrEqual(4.5);
    expect(dark).toBeGreaterThanOrEqual(4.5);

    // Documented fixtures from Plan 0 Task 11 (rounded).
    expect(light).toBeCloseTo(5.89, 2);
    expect(dark).toBeCloseTo(12.9, 1);
  });
});
