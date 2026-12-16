#!/usr/bin/env node
/**
 * Live-doc metadata gate.
 *
 * Non-ADR live docs must start with front matter:
 *   ---
 *   audience: developer | operator | maintainer | security | product | design
 *   status: active
 *   title: <human title>
 *   ---
 *
 * ADRs must carry `Status:` and `Date:` in the header and every ADR file must
 * appear in docs/ADR/README.md.
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");

const AUDIENCES = new Set([
  "developer",
  "operator",
  "maintainer",
  "security",
  "product",
  "design",
  "public",
  "customer",
]);

const failures = [];

function walkMd(dir, acc = [], { skipHistory = false } = {}) {
  if (!existsSync(dir)) return acc;
  for (const ent of readdirSync(dir, { withFileTypes: true })) {
    const abs = join(dir, ent.name);
    if (ent.isDirectory()) {
      if (skipHistory && ["archive", "superpowers"].includes(ent.name)) continue;
      walkMd(abs, acc, { skipHistory });
    } else if (ent.name.endsWith(".md")) {
      acc.push(abs);
    }
  }
  return acc;
}

function liveDocs() {
  const docs = [];
  const root = REPO_ROOT;
  for (const name of readdirSync(root)) {
    const abs = join(root, name);
    if (statSync(abs).isFile() && name.endsWith(".md")) docs.push(abs);
  }
  docs.push(...walkMd(join(root, "docs"), [], { skipHistory: true }));
  // The superpowers index itself is live.
  const sp = join(root, "docs", "superpowers", "README.md");
  if (existsSync(sp)) docs.push(sp);
  for (const pat of [
    "apps",
    join("crates"),
    join("bundles"),
    join("deploy"),
    join("examples"),
  ]) {
    const base = join(root, pat);
    if (!existsSync(base)) continue;
    if (pat === "apps" || pat === "crates" || pat === "bundles") {
      for (const ent of readdirSync(base, { withFileTypes: true })) {
        if (!ent.isDirectory()) continue;
        if (pat === "crates") {
          const sub = join(base, ent.name);
          for (const f of ["README.md"]) {
            const p = join(sub, f);
            if (existsSync(p)) docs.push(p);
          }
        } else {
          const p = join(base, ent.name, "README.md");
          if (existsSync(p)) docs.push(p);
        }
      }
    } else {
      const p = join(base, "README.md");
      if (existsSync(p)) docs.push(p);
    }
  }
  for (const p of [
    join(root, "apps", "forge-admin", "web", "PRODUCT.md"),
    join(root, "apps", "forge-admin", "web", "DESIGN.md"),
  ]) {
    if (existsSync(p)) docs.push(p);
  }
  return [...new Set(docs)];
}

function rel(abs) {
  return abs.slice(REPO_ROOT.length + 1).replace(/\\/g, "/");
}

function parseFrontMatter(raw) {
  const text = raw.replace(/^\uFEFF/, "");
  if (!text.startsWith("---\n") && !text.startsWith("---\r\n")) return null;
  const end = text.indexOf("\n---", 4);
  if (end < 0) return null;
  const meta = {};
  for (const line of text.slice(4, end).split(/\r?\n/)) {
    const m = line.match(/^([A-Za-z0-9_-]+)\s*:\s*(.+?)\s*$/);
    if (m) meta[m[1].toLowerCase()] = m[2].replace(/^["']|["']$/g, "");
  }
  return meta;
}

const files = liveDocs().filter((p) => !rel(p).startsWith("docs/ADR/"));
for (const file of files) {
  const path = rel(file);
  const raw = readFileSync(file, "utf8");
  const meta = parseFrontMatter(raw);
  if (!meta) {
    failures.push(`${path}: missing front matter (audience/status/title)`);
    continue;
  }
  if (!AUDIENCES.has((meta.audience || "").toLowerCase())) {
    failures.push(`${path}: invalid or missing audience`);
  }
  if ((meta.status || "").toLowerCase() !== "active") {
    failures.push(`${path}: status must be "active" (use docs/archive for history)`);
  }
  if (!meta.title) failures.push(`${path}: missing title`);
}

const adrDir = join(REPO_ROOT, "docs", "ADR");
const indexFile = join(adrDir, "README.md");
const indexText = existsSync(indexFile) ? readFileSync(indexFile, "utf8") : "";
for (const ent of readdirSync(adrDir, { withFileTypes: true })) {
  if (!ent.isFile() || !ent.name.endsWith(".md") || ent.name === "README.md") {
    continue;
  }
  const path = rel(join(adrDir, ent.name));
  const header = readFileSync(join(adrDir, ent.name), "utf8").split(/\r?\n/).slice(0, 15);
  if (!header.some((line) => /^Status:\s*(Proposed|Accepted|Superseded)/.test(line))) {
    failures.push(`${path}: header needs "Status: Proposed|Accepted|Superseded"`);
  }
  if (!header.some((line) => /^Date:\s*\d{4}-\d{2}-\d{2}/.test(line))) {
    failures.push(`${path}: header needs "Date: YYYY-MM-DD"`);
  }
  if (!indexText.includes(ent.name)) {
    failures.push(`${path}: missing from docs/ADR/README.md index`);
  }
}

if (failures.length > 0) {
  console.error("docs-meta violations:");
  for (const f of failures) console.error(`  ${f}`);
  process.exit(1);
}

console.log(`docs-meta OK (${files.length} live docs + ${readdirSync(adrDir).filter((n) => n.endsWith(".md") && n !== "README.md").length} ADRs)`);
