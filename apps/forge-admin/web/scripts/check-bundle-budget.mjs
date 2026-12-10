#!/usr/bin/env node
/**
 * Bundle budget gate vs the recorded baseline.
 *
 *   node scripts/check-bundle-budget.mjs
 *
 * Budgets (relative to docs/superpowers/baselines/2026-12-10-frontend-bundle-baseline.json):
 *   - first-load icon packs (ri-/lucide- referenced from entry) ≤ 60 kB gzip
 *   - first-route gzip (largest index-*.js + CSS + first-load icons)
 *     ≤ 75% of baseline (entry + icon packs + CSS)
 *   - entry index-*.js gzip ≤ baseline entry + 40 kB (menu icon subset is inlined)
 *   - any chunk not in the baseline family ≤ 100 kB gzip
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = path.resolve(HERE, "..");
const DIST = path.join(WEB_ROOT, "dist");
const BASELINE = path.resolve(
  WEB_ROOT,
  "../../../docs/superpowers/baselines/2026-12-10-frontend-bundle-baseline.json",
);

const ICON_FIRST_LOAD_GZIP_MAX = 60 * 1024;
const NEW_CHUNK_GZIP_MAX = 100 * 1024;
/** Headroom for the generated menu icon subset inlined into the entry. */
const ENTRY_SUBSET_HEADROOM = 40 * 1024;

function walk(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const name of fs.readdirSync(dir)) {
    const full = path.join(dir, name);
    const st = fs.statSync(full);
    if (st.isDirectory()) walk(full, out);
    else if (/\.(js|css)$/.test(name)) out.push(full);
  }
  return out;
}

function chunkFamily(file) {
  const base = path.basename(file);
  // Strip content hash: name-HASH.ext → name
  return base.replace(/-[A-Za-z0-9_-]{6,}(?=\.(js|css)$)/, "");
}

function isIconPack(file) {
  const base = path.basename(file);
  return /^(ri|lucide)-/.test(base) || /iconify/.test(base);
}

function isEntry(file) {
  return /^index-.*\.js$/.test(path.basename(file));
}

function isCss(file) {
  return file.endsWith(".css");
}

function measure() {
  const files = walk(DIST);
  if (!files.length) {
    console.error(`no dist assets under ${DIST}; run build first`);
    process.exit(2);
  }
  return files.map((full) => {
    const buf = fs.readFileSync(full);
    const rel = path.relative(DIST, full).replace(/\\/g, "/");
    return {
      file: rel,
      family: chunkFamily(rel),
      bytes: buf.length,
      gzip: gzipSync(buf).length,
      buf,
    };
  });
}

/** Eager icon packs listed from index.html (script / modulepreload only). */
function eagerIconRefs() {
  const htmlPath = path.join(DIST, "index.html");
  if (!fs.existsSync(htmlPath)) return new Set();
  const html = fs.readFileSync(htmlPath, "utf8");
  const refs = new Set();
  for (const m of html.matchAll(
    /(?:src|href)=["']([^"']*\/(?:ri|lucide)-[^"']+\.js)["']/g,
  )) {
    const rel = m[1].replace(/^\//, "");
    refs.add(rel.startsWith("assets/") ? rel : `assets/${path.basename(rel)}`);
  }
  return refs;
}

if (!fs.existsSync(BASELINE)) {
  console.error(`missing baseline: ${BASELINE}`);
  process.exit(2);
}

const baseline = JSON.parse(fs.readFileSync(BASELINE, "utf8"));
const current = measure();
const byFamily = new Map(current.map((c) => [c.family, c]));

const entryCandidates = current.filter((c) => isEntry(c.file));
const entry = entryCandidates.sort((a, b) => b.bytes - a.bytes)[0];
if (!entry) {
  console.error("missing entry index-*.js in dist");
  process.exit(2);
}
const css = current.filter((c) => isCss(c.file)).sort((a, b) => b.bytes - a.bytes)[0];
const baselineEntry = baseline.chunks
  .filter((c) => isEntry(c.file))
  .sort((a, b) => b.bytes - a.bytes)[0];
const baselineCss = baseline.chunks
  .filter((c) => isCss(c.file))
  .sort((a, b) => b.bytes - a.bytes)[0];
const baselineIcons = baseline.chunks.filter((c) => isIconPack(c.file));
const baselineIconGzip = baselineIcons.reduce((sum, c) => sum + c.gzip, 0);
const baselineFirstRoute =
  (baselineEntry?.gzip ?? 0) + baselineIconGzip + (baselineCss?.gzip ?? 0);

const iconRefs = eagerIconRefs();
const firstLoadIcons = current.filter(
  (c) => isIconPack(c.file) && iconRefs.has(c.file),
);
const firstLoadIconGzip = firstLoadIcons.reduce((sum, c) => sum + c.gzip, 0);
const firstRouteGzip = entry.gzip + (css?.gzip ?? 0) + firstLoadIconGzip;

/**
 * `index.html` only sees modulepreload links, so a pack pulled by a dynamic
 * import never shows up there. Read the entry chunk as well: if the full icon
 * collections are reachable from it, the "first-load icons 0 B" line would stay
 * green while every user still downloads them.
 */
const iconPacks = current.filter((c) => isIconPack(c.file));
const onDemandIconGzip = iconPacks.reduce((sum, c) => sum + c.gzip, 0);
const entrySource = fs.readFileSync(path.join(DIST, entry.file), "utf8");
const iconPacksInEntry = iconPacks.filter((c) => entrySource.includes(c.file));

const failures = [];

if (firstLoadIconGzip > ICON_FIRST_LOAD_GZIP_MAX) {
  failures.push(
    `first-load icon packs gzip ${firstLoadIconGzip} > ${ICON_FIRST_LOAD_GZIP_MAX} (baseline ${baselineIconGzip})`,
  );
}

if (iconPacksInEntry.length) {
  failures.push(
    `icon packs reachable from the entry chunk: ${iconPacksInEntry.map((c) => c.file).join(", ")}`,
  );
}

const indexBudget = (baselineEntry?.gzip ?? 0) + ENTRY_SUBSET_HEADROOM;
if (entry.gzip > indexBudget) {
  failures.push(
    `entry gzip ${entry.gzip} > baseline+subset ${indexBudget} (baseline ${baselineEntry?.gzip})`,
  );
}

const firstRouteBudget = Math.floor(baselineFirstRoute * 0.75);
if (firstRouteGzip > firstRouteBudget) {
  failures.push(
    `first-route gzip ${firstRouteGzip} > 75% baseline ${firstRouteBudget} (baseline ${baselineFirstRoute})`,
  );
}

const baselineFamilies = new Set(
  baseline.chunks.map((c) => chunkFamily(c.file)),
);
for (const chunk of current) {
  if (baselineFamilies.has(chunk.family)) continue;
  if (chunk.gzip > NEW_CHUNK_GZIP_MAX) {
    failures.push(
      `new chunk ${chunk.file} gzip ${chunk.gzip} > ${NEW_CHUNK_GZIP_MAX}`,
    );
  }
}

console.log("bundle budget:");
console.log(
  `  first-load icons  ${firstLoadIconGzip.toLocaleString()} B gzip  (max ${ICON_FIRST_LOAD_GZIP_MAX.toLocaleString()}; refs ${[...iconRefs].join(", ") || "none"})`,
);
console.log(
  `  on-demand icons   ${onDemandIconGzip.toLocaleString()} B gzip  (${iconPacks.length} pack(s), none referenced from the entry)`,
);
console.log(
  `  entry             ${entry.gzip.toLocaleString()} B gzip  (max ${indexBudget.toLocaleString()})`,
);
console.log(
  `  first-route       ${firstRouteGzip.toLocaleString()} B gzip  (max ${firstRouteBudget.toLocaleString()})`,
);
console.log(`  chunks            ${current.length}  (baseline ${baseline.chunks.length})`);

if (failures.length) {
  console.error("\nBUNDLE BUDGET FAIL:");
  for (const line of failures) console.error(`  ${line}`);
  process.exit(1);
}

console.log("\nBUNDLE BUDGET OK.");
// Silence unused
void byFamily;
