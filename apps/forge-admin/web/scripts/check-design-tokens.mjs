#!/usr/bin/env node
/**
 * Design token gate (error mode after D10).
 *
 * Any rule count above the baseline fails. Baseline is zeroed: new literals
 * and multi-primary toolbars are regressions.
 *
 *   node scripts/check-design-tokens.mjs            # compare against baseline
 *   node scripts/check-design-tokens.mjs --write    # rewrite the baseline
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
  const result = {};

  const rawSpacing = [];
  const rawFontSize = [];
  const rawRadius = [];
  const rawWeight = [];
  const colorLiterals = [];
  const antVars = [];
  const layoutTransitions = [];

  for (const { name, text } of sheets) {
    for (const m of text.matchAll(
      /(?:^|[;{])\s*(padding|margin|gap)(?:-[a-z]+)*\s*:\s*([^;}]+)/g,
    )) {
      const value = m[2].trim();
      const bare = [...value.matchAll(/(\d+(?:\.\d+)?)(?:px|rem)\b/g)];
      if (!bare.length) continue;
      rawSpacing.push({ file: name, value });
      for (const n of bare) {
        if (!SPACE_SCALE.has(n[1])) rawSpacing.at(-1).offGrid = true;
      }
    }
    for (const m of text.matchAll(/font-size\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-/.test(m[1])) rawFontSize.push({ file: name, value: m[1].trim() });
    }
    for (const m of text.matchAll(/border-radius\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-radius|50%|inherit/.test(m[1])) {
        rawRadius.push({ file: name, value: m[1].trim() });
      }
    }
    for (const m of text.matchAll(/font-weight\s*:\s*([^;}]+)/g)) {
      if (!/var\(--fa-weight/.test(m[1])) rawWeight.push({ file: name, value: m[1].trim() });
    }
    for (const m of text.matchAll(
      /#[0-9a-fA-F]{3,8}\b|(?<!var\(--fa-[^)]*)\b(?:oklch|rgba?|hsla?)\(/g,
    )) {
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
    const reexport = text.match(/export\s*\{[^}]+\}\s*from\s*["']([^"']+)["']/);
    if (!reexport) return true;
    const targetTsx = path.resolve(path.dirname(f), `${reexport[1]}.tsx`);
    if (!fs.existsSync(targetTsx)) return true;
    return !/AdminPage|AdminState|IntegrationsKindPage/.test(
      fs.readFileSync(targetTsx, "utf8"),
    );
  });

  // One primary per *toolbar* (AiPageToolbar / ActionOverflow / page extra Space),
  // not per file (drawers and empty-state CTAs are separate surfaces).
  const multiPrimary = [];
  for (const file of sourceFiles) {
    if (!/\.tsx$/.test(file)) continue;
    const text = fs.readFileSync(file, "utf8");
    const blocks = [
      ...text.matchAll(/<AiPageToolbar[\s\S]*?<\/AiPageToolbar>/g),
      ...text.matchAll(/className="fa-action-overflow"[\s\S]*?<\/Space>/g),
      ...text.matchAll(/className="fa-protable-toolbar-start"[\s\S]*?<\/div>/g),
    ];
    for (const block of blocks) {
      if ((block[0].match(/type="primary"/g) ?? []).length >= 2) {
        multiPrimary.push(file);
        break;
      }
    }
  }

  result["raw-spacing"] = { count: rawSpacing.length, samples: rawSpacing.slice(0, 5) };
  result["off-grid-spacing"] = {
    count: rawSpacing.filter((s) => s.offGrid).length,
    samples: rawSpacing.filter((s) => s.offGrid).slice(0, 5),
  };
  result["raw-font-size"] = { count: rawFontSize.length, samples: rawFontSize.slice(0, 5) };
  result["raw-radius"] = { count: rawRadius.length, samples: rawRadius.slice(0, 5) };
  result["raw-font-weight"] = { count: rawWeight.length, samples: rawWeight.slice(0, 5) };
  result["color-literals"] = { count: colorLiterals.length, samples: colorLiterals.slice(0, 5) };
  result["ant-variables"] = { count: antVars.length, samples: antVars.slice(0, 5) };
  result["layout-transition"] = {
    count: layoutTransitions.length,
    samples: layoutTransitions.slice(0, 5),
  };
  result["pages-without-shell"] = {
    count: pagesWithoutShell.length,
    samples: pagesWithoutShell.slice(0, 5),
  };
  result["multi-primary-files"] = {
    count: multiPrimary.length,
    samples: multiPrimary.map((f) => path.relative(WEB_ROOT, f)).slice(0, 5),
  };

  return result;
}

const current = rules();
const write = process.argv.includes("--write");

if (write) {
  const payload = {
    generatedAt: new Date().toISOString().slice(0, 10),
    note: "Error-mode baseline (D10). Every rule must stay at zero.",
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
const failures = [];

for (const [name, result] of Object.entries(current)) {
  const allowed = baseline[name] ?? 0;
  const ok = result.count <= allowed;
  if (!ok) failures.push(name);
  const mark = !ok ? "✗" : result.count < allowed ? "↓" : " ";
  console.log(`${mark} ${name.padEnd(24)} ${result.count} (baseline ${allowed})`);
  if (!ok && result.samples?.length) {
    for (const sample of result.samples.slice(0, 3)) {
      console.log(`    → ${typeof sample === "string" ? sample : JSON.stringify(sample)}`);
    }
  }
}

if (failures.length) {
  console.error(`\n${failures.length} design rule(s) failed: ${failures.join(", ")}`);
  process.exit(1);
}

console.log("\nDESIGN TOKENS OK.");
