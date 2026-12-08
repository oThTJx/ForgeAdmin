#!/usr/bin/env node
/**
 * Validate Iconify ids in Rust MenuSeed literals and known frontend fallbacks.
 *
 * Scans `icon: Some("prefix:name")` across the repo and checks each id against
 * offline `@iconify-json/ri` / `@iconify-json/lucide` collections.
 *
 * Usage:
 *   node scripts/check-menu-icons.mjs
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");
const WEB_ROOT = join(REPO_ROOT, "apps/forge-admin/web");
const require = createRequire(join(WEB_ROOT, "package.json"));

const SCAN_ROOTS = [
  "crates/modules",
  "apps/forge-admin/server/src",
  "scripts/ai-authoring/fixtures",
];

/** Frontend fallback icons that must also resolve (Task 4 consumers). */
const EXTRA_ICON_IDS = [
  "ri:folder-line",
  "ri:error-warning-line",
  "lucide:circle-question-mark",
];

const ICON_RE =
  /icon:\s*Some\(\s*"([a-z0-9-]+:[A-Za-z0-9-]+)"\s*\.into\(\)\s*\)/g;

function walk(dir, out = []) {
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir)) {
    if (name === "target" || name === "node_modules" || name === ".git") continue;
    const p = join(dir, name);
    const st = statSync(p);
    if (st.isDirectory()) walk(p, out);
    else if (name.endsWith(".rs") || name.endsWith(".ts") || name.endsWith(".tsx")) {
      out.push(p);
    }
  }
  return out;
}

function loadCollection(prefix) {
  try {
    // Prefer icons.json — the package JS export nests IconifyJSON under `.icons`.
    const jsonPath = join(
      WEB_ROOT,
      "node_modules",
      "@iconify-json",
      prefix,
      "icons.json",
    );
    const data = JSON.parse(readFileSync(jsonPath, "utf8"));
    const icons = data.icons;
    if (!icons || typeof icons !== "object") {
      throw new Error(`@iconify-json/${prefix}/icons.json missing icons map`);
    }
    return new Set(Object.keys(icons));
  } catch (err) {
    console.error(
      `check-menu-icons: failed to load @iconify-json/${prefix} from ${WEB_ROOT}: ${err.message}`,
    );
    process.exit(1);
  }
}

const collections = {
  ri: loadCollection("ri"),
  lucide: loadCollection("lucide"),
};

const violations = [];

function checkId(id, loc) {
  const [prefix, name] = id.split(":");
  if (!prefix || !name) {
    violations.push(`${loc}: malformed icon id "${id}"`);
    return;
  }
  const set = collections[prefix];
  if (!set) {
    violations.push(`${loc}: unsupported icon prefix "${prefix}" in "${id}"`);
    return;
  }
  if (!set.has(name)) {
    violations.push(`${loc}: unknown icon "${id}"`);
  }
}

for (const root of SCAN_ROOTS) {
  const abs = join(REPO_ROOT, root);
  for (const file of walk(abs)) {
    const text = readFileSync(file, "utf8");
    const rel = relative(REPO_ROOT, file).replaceAll("\\", "/");
    let match;
    const re = new RegExp(ICON_RE.source, "g");
    while ((match = re.exec(text)) !== null) {
      const id = match[1];
      const line = text.slice(0, match.index).split(/\r?\n/).length;
      checkId(id, `${rel}:${line}`);
    }
  }
}

for (const id of EXTRA_ICON_IDS) {
  checkId(id, "scripts/check-menu-icons.mjs#EXTRA_ICON_IDS");
}

if (violations.length) {
  console.error("MENU ICONS violations:");
  for (const v of violations) console.error(`  ${v}`);
  process.exit(1);
}

console.log("MENU ICONS OK.");
