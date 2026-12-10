#!/usr/bin/env node
/**
 * Design token gate.
 *
 * Warn mode: it never blocks a change that keeps or lowers a count. It fails
 * only when a rule *increases*, which is what stops the design system from
 * drifting further while the refactor lands. Task D10 flips the baselines to
 * zero and this becomes an error gate.
 *
 *   node scripts/check-design-tokens.mjs            # compare against baseline
 *   node scripts/check-design-tokens.mjs --write    # rewrite the baseline
 *
 * Counts are per CSS *declaration*, across src/styles/*.css excluding
 * tokens.css (the single source of numeric truth).
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = path.resolve(HERE, "..");
const STYLES = path.join(WEB_ROOT, "src/styles");
const SRC = path.join(WEB_ROOT, "src");
const BASELINE = path.resolve(
  WEB_ROOT,
  "../../../docs/superpowers/baselines/2026-12-10-frontend-design-baseline.json",
);

const SPACE_SCALE = new Set(["0", "1", "2", "3", "4", "8", "12", "16", "20", "24", "32"]);

function stylesheets() {
  return fs
    .readdirSync(STYLES)
    .filter((f) => f.endsWith(".css") && f !== "tokens.css")
    .map((name) => ({
      name,
      text: fs.readFileSync(path.join(STYLES, name), "utf8").replace(/\/\*[\s\S]*?\*\//g, ""),
    }));
}

function walk(dir, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const target = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(target, acc);
    else if (/\.(ts|tsx)$/.test(entry.name)) acc.push(target);
  }
  return acc;
}

function rules() {
  const sheets = stylesheets();
  const rules = {};

  const rawSpacing = [];
  const rawFontSize = [];
  const rawRadius = [];
  const rawWeight = [];
  const colorLiterals = [];
  const antVars = [];
  const layoutTransitions = [];

  for (const { name, text } of sheets) {
    for (const m of text.matchAll(/(?:^|[;{])\s*(padding|margin|gap)(?:-[a-z-]+)?\s*:\s*([^;}]+)/g)) {
      const value = m[2];
      if (!/\d+(?:\.\d+)?(?:px|rem)/.test(value)) continue;
      rawSpacing.push({ file: name, value: value.trim() });
      for (const n of value.matchAll(/(\d+(?:\.\d+)?)(?:px|rem)/g)) {
        if (!SPACE_SCALE.has(n[1])) rawSpacing.at(-1).offGrid = true;
      }
    }
    for (const m of text.matchAll(/font-size\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-font/.test(m[1])) rawFontSize.push({ file: name, value: m[1].trim() });
    }
    for (const m of text.matchAll(/border-radius\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-radius/.test(m[1]) && !/50%/.test(m[1])) rawRadius.push({ file: name, value: m[1].trim() });
    }
    for (const m of text.matchAll(/font-weight\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-weight/.test(m[1])) rawWeight.push({ file: name, value: m[1].trim() });
    }
    for (const m of text.matchAll(/#[0-9a-fA-F]{3,8}\b|oklch\(|rgba?\(|hsla?\(/g)) {
      colorLiterals.push({ file: name, value: m[0] });
    }
    for (const m of text.matchAll(/var\(--ant-[\w-]+/g)) antVars.push({ file: name, value: m[0] });
    for (const m of text.matchAll(/transition\s*:\s*([^;}]+)/g)) {
      if (/\b(width|height|padding|margin)\b/.test(m[1])) {
        layoutTransitions.push({ file: name, value: m[1].trim() });
      }
    }
  }

  const sourceFiles = walk(SRC).filter((f) => !/\.test\./.test(f));
  // Product pages live under src/modules/**/page.tsx (CRUD shells count).
  const pages = sourceFiles.filter(
    (f) =>
      /src[\\/]modules[\\/].*[\\/]page\.tsx$/i.test(f) ||
      (/src[\\/](pages|admin[\\/]modules)[\\/]/.test(f) && /\.tsx$/i.test(f)),
  );
  const pagesWithoutShell = pages.filter((f) => {
    const text = fs.readFileSync(f, "utf8");
    if (/AdminPage|AdminState|CrudModalPage|CrudDrawerPage|IntegrationsKindPage/.test(text)) {
      return false;
    }
    // channels/mail/sms are one-line re-exports of IntegrationsPage (AdminPage).
    const reexport = text.match(/export\s*\{[^}]+\}\s*from\s*["']([^"']+)["']/);
    if (!reexport) return true;
    const targetTsx = path.resolve(path.dirname(f), `${reexport[1]}.tsx`);
    if (!fs.existsSync(targetTsx)) return true;
    return !/AdminPage|AdminState|IntegrationsKindPage/.test(
      fs.readFileSync(targetTsx, "utf8"),
    );
  });

  const primarySites = sourceFiles.filter(
    (f) => (fs.readFileSync(f, "utf8").match(/type="primary"/g) ?? []).length >= 2,
  );

  rules["raw-spacing"] = { count: rawSpacing.length, samples: rawSpacing.slice(0, 5) };
  rules["off-grid-spacing"] = {
    count: rawSpacing.filter((s) => s.offGrid).length,
    samples: rawSpacing.filter((s) => s.offGrid).slice(0, 5),
  };
  rules["raw-font-size"] = { count: rawFontSize.length, samples: rawFontSize.slice(0, 5) };
  rules["raw-radius"] = { count: rawRadius.length, samples: rawRadius.slice(0, 5) };
  rules["raw-font-weight"] = { count: rawWeight.length, samples: rawWeight.slice(0, 5) };
  rules["color-literals"] = { count: colorLiterals.length, samples: colorLiterals.slice(0, 5) };
  rules["ant-variables"] = { count: antVars.length, samples: antVars.slice(0, 5) };
  rules["layout-transition"] = { count: layoutTransitions.length, samples: layoutTransitions.slice(0, 5) };
  rules["pages-without-shell"] = { count: pagesWithoutShell.length, samples: pagesWithoutShell.slice(0, 5) };
  rules["multi-primary-files"] = {
    count: primarySites.length,
    samples: primarySites.map((f) => path.relative(WEB_ROOT, f)).slice(0, 5),
  };

  return rules;
}

const current = rules();
const write = process.argv.includes("--write");

if (write) {
  const payload = {
    generatedAt: new Date().toISOString().slice(0, 10),
    note: "Warn-mode baseline. Counts may only go down. Task D10 sets them to zero and turns the gate into an error.",
    rules: Object.fromEntries(Object.entries(current).map(([k, v]) => [k, v.count])),
  };
  fs.mkdirSync(path.dirname(BASELINE), { recursive: true });
  fs.writeFileSync(BASELINE, `${JSON.stringify(payload, null, 2)}\n`, "utf8");
  console.log(`wrote ${path.relative(process.cwd(), BASELINE)}`);
  for (const [name, value] of Object.entries(payload.rules)) {
    console.log(`  ${name.padEnd(24)} ${value}`);
  }
  process.exit(0);
}

if (!fs.existsSync(BASELINE)) {
  console.error(`missing baseline: ${BASELINE}\nrun with --write first`);
  process.exit(2);
}

const baseline = JSON.parse(fs.readFileSync(BASELINE, "utf8")).rules;
const regressions = [];

for (const [name, result] of Object.entries(current)) {
  const allowed = baseline[name] ?? 0;
  const status = result.count > allowed ? "REGRESSED" : result.count < allowed ? "improved" : "ok";
  if (status === "REGRESSED") regressions.push(name);
  console.log(`${status === "ok" ? " " : status === "improved" ? "↓" : "✗"} ${name.padEnd(24)} ${result.count} (baseline ${allowed})`);
}

if (regressions.length) {
  console.error(`\n${regressions.length} design rule(s) regressed: ${regressions.join(", ")}`);
  process.exit(1);
}

console.log("\nDESIGN TOKENS OK.");