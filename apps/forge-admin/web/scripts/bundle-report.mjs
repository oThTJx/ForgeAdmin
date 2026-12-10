#!/usr/bin/env node
/**
 * Per-chunk size report for the admin SPA build.
 *
 *   node scripts/bundle-report.mjs
 *   node scripts/bundle-report.mjs --write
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

function report() {
  const files = walk(DIST);
  if (!files.length) {
    console.error(`no dist assets under ${DIST}; run build first`);
    process.exit(2);
  }
  const chunks = files
    .map((full) => {
      const buf = fs.readFileSync(full);
      const rel = path.relative(DIST, full).replace(/\\/g, "/");
      return {
        file: rel,
        bytes: buf.length,
        gzip: gzipSync(buf).length,
      };
    })
    .sort((a, b) => b.bytes - a.bytes);

  const totals = chunks.reduce(
    (acc, c) => {
      acc.bytes += c.bytes;
      acc.gzip += c.gzip;
      if (c.file.endsWith(".js")) {
        acc.jsBytes += c.bytes;
        acc.jsGzip += c.gzip;
        acc.jsCount += 1;
      } else {
        acc.cssBytes += c.bytes;
        acc.cssGzip += c.gzip;
        acc.cssCount += 1;
      }
      return acc;
    },
    {
      bytes: 0,
      gzip: 0,
      jsBytes: 0,
      jsGzip: 0,
      jsCount: 0,
      cssBytes: 0,
      cssGzip: 0,
      cssCount: 0,
    },
  );

  return { generatedAt: new Date().toISOString().slice(0, 10), totals, chunks };
}

const data = report();
const { totals, chunks } = data;

console.log(
  `JS  ${totals.jsCount} files  ${totals.jsBytes.toLocaleString()} B  gzip ${totals.jsGzip.toLocaleString()} B`,
);
console.log(
  `CSS ${totals.cssCount} files  ${totals.cssBytes.toLocaleString()} B  gzip ${totals.cssGzip.toLocaleString()} B`,
);
console.log(
  `ALL ${chunks.length} files  ${totals.bytes.toLocaleString()} B  gzip ${totals.gzip.toLocaleString()} B`,
);
console.log("");
for (const c of chunks.slice(0, 25)) {
  const name = c.file.padEnd(48);
  console.log(
    `${name} ${String(c.bytes).padStart(10)}  gzip ${String(c.gzip).padStart(9)}`,
  );
}
if (chunks.length > 25) {
  console.log(`… ${chunks.length - 25} more`);
}

if (process.argv.includes("--write")) {
  fs.mkdirSync(path.dirname(BASELINE), { recursive: true });
  fs.writeFileSync(BASELINE, `${JSON.stringify(data, null, 2)}\n`, "utf8");
  console.log(`\nwrote ${path.relative(process.cwd(), BASELINE)}`);
}
