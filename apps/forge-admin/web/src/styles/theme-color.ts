const DARK_INK = "#141824";
const CONTROL_DARK_INK = "#202529";
const LIGHT_INK = "#f8fafc";

function gamma(value: number): number {
  const channel = value / 255;
  return channel <= 0.04045
    ? channel / 12.92
    : ((channel + 0.055) / 1.055) ** 2.4;
}

function linearToSrgb(value: number): number {
  const channel = value <= 0.0031308
    ? value * 12.92
    : 1.055 * value ** (1 / 2.4) - 0.055;
  return Math.max(0, Math.min(255, channel * 255));
}

function toHex(rgb: [number, number, number]): string {
  return `#${rgb
    .map((value) => Math.round(value).toString(16).padStart(2, "0"))
    .join("")}`;
}

export function parseColor(color: string): [number, number, number] {
  const value = color.trim();
  if (value.startsWith("#")) {
    const raw = value.slice(1);
    const expanded =
      raw.length === 3
        ? raw
            .split("")
            .map((character) => `${character}${character}`)
            .join("")
        : raw;
    if (!/^[0-9a-f]{6}$/i.test(expanded)) {
      throw new Error(`unsupported color: ${color}`);
    }
    return [
      Number.parseInt(expanded.slice(0, 2), 16),
      Number.parseInt(expanded.slice(2, 4), 16),
      Number.parseInt(expanded.slice(4, 6), 16),
    ];
  }

  const oklch = value.match(
    /^oklch\(\s*([0-9.]+)%\s+([0-9.]+)\s+([0-9.]+)(?:deg)?\s*\)$/i,
  );
  if (!oklch) throw new Error(`unsupported color: ${color}`);
  const lightness = Number(oklch[1]) / 100;
  const chroma = Number(oklch[2]);
  const hue = (Number(oklch[3]) * Math.PI) / 180;
  const a = chroma * Math.cos(hue);
  const b = chroma * Math.sin(hue);
  const lPrime = lightness + 0.3963377774 * a + 0.2158037573 * b;
  const mPrime = lightness - 0.1055613458 * a - 0.0638541728 * b;
  const sPrime = lightness - 0.0894841775 * a - 1.291485548 * b;
  const l = lPrime ** 3;
  const m = mPrime ** 3;
  const s = sPrime ** 3;
  return [
    linearToSrgb(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    linearToSrgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    linearToSrgb(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s),
  ];
}

function mixColor(from: string, to: string, amount: number): string {
  const source = parseColor(from);
  const target = parseColor(to);
  const ratio = Math.max(0, Math.min(1, amount));
  return toHex(
    source.map((value, index) => value + (target[index] - value) * ratio) as [
      number,
      number,
      number,
    ],
  );
}

export function relativeLuminance(color: string): number {
  const [red, green, blue] = parseColor(color).map(gamma);
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

export function contrastRatio(foreground: string, background: string): number {
  const first = relativeLuminance(foreground);
  const second = relativeLuminance(background);
  return (Math.max(first, second) + 0.05) / (Math.min(first, second) + 0.05);
}

export function readableForeground(background: string): string {
  return contrastRatio(LIGHT_INK, background) >= contrastRatio(CONTROL_DARK_INK, background)
    ? LIGHT_INK
    : CONTROL_DARK_INK;
}

export function ensureControlPair(background: string): {
  background: string;
  foreground: string;
} {
  const preferred = readableForeground(background);
  if (contrastRatio(preferred, background) >= 4.5) {
    return { background, foreground: preferred };
  }

  for (let step = 1; step <= 20; step += 1) {
    const candidate = mixColor(background, DARK_INK, step / 20);
    const foreground = readableForeground(candidate);
    if (contrastRatio(foreground, candidate) >= 4.5) {
      return { background: candidate, foreground };
    }
  }

  for (let step = 1; step <= 20; step += 1) {
    const candidate = mixColor(background, LIGHT_INK, step / 20);
    const foreground = readableForeground(candidate);
    if (contrastRatio(foreground, candidate) >= 4.5) {
      return { background: candidate, foreground };
    }
  }

  return { background: CONTROL_DARK_INK, foreground: LIGHT_INK };
}

export function ensureContrast(color: string, background: string, minimum = 4.5): string {
  if (contrastRatio(color, background) >= minimum) return color;
  const target =
    relativeLuminance(background) >= relativeLuminance(color) ? DARK_INK : LIGHT_INK;
  for (let step = 1; step <= 20; step += 1) {
    const candidate = mixColor(color, target, step / 20);
    if (contrastRatio(candidate, background) >= minimum) return candidate;
  }
  return target;
}
