/** Control-plane money helpers (USD ↔ micros). */

export const MICROS_PER_USD = 1_000_000;

export function usdToMicros(value: number | string | null | undefined): number | null {
  if (value === undefined || value === null || value === "") return null;
  const usd = Number(value);
  if (!Number.isFinite(usd) || usd < 0) return null;
  return Math.round(usd * MICROS_PER_USD);
}

export function microsToUsd(micros: number | null | undefined): number | undefined {
  if (micros == null || !Number.isFinite(micros)) return undefined;
  return Math.round((micros / MICROS_PER_USD) * 10_000) / 10_000;
}

export function formatUsdFromMicros(micros: number | null | undefined): string {
  const usd = microsToUsd(micros);
  if (usd == null) return "—";
  return `$${usd.toLocaleString(undefined, {
    minimumFractionDigits: 2,
    maximumFractionDigits: 4,
  })}`;
}
