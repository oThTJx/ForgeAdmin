#!/usr/bin/env node
/**
 * Live-doc link / path / command honesty gate.
 *
 * Fails on:
 *   - dead relative Markdown links
 *   - backticked repo-relative paths that do not exist
 *   - flat module paths (crates/modules/forge-module-* without <kind>)
 *   - `cargo test --test` targets that do not exist
 *   - `node` / `bash` / `powershell -File` scripts that do not exist
 *   - deleted module features used as live commands (orders / affiliate)
 *
 * Live docs are discovered automatically. Historical trees
 * (`docs/archive/`, `docs/superpowers/` except its README) are excluded.
 *
 * Usage:
 *   node scripts/check-docs-links.mjs
 *   node scripts/check-docs-links.mjs --fixture dead-link
 *   node scripts/check-docs-links.mjs --fixture dead-command
 *   node scripts/check-docs-links.mjs --fixture valid
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, normalize, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");
const FIXTURE_ROOT = join(__dirname, "check-docs-links.fixtures");

const MODULE_KINDS = ["platform", "app", "hosted", "internal"];

/** Normative docs intentionally name forbidden package trees to explain what must not exist. */
const INTENTIONALLY_ABSENT_PATHS = new Set([
  "crates/capabilities",
  "crates/plugins",
  "crates/extensions",
]);

/** Paths that intentionally document deleted modules. */
const DELETION_DOC_FILES = new Set([
  "CHANGELOG.md",
  "docs/UPGRADING.md",
  "docs/ADR/030-module-kind-and-app-scope.md",
]);

/** Files whose entries describe historical paths; check links only. */
const HISTORICAL_PATH_FILES = new Set(["CHANGELOG.md"]);

const DELETED_FEATURES = new Set(["orders", "affiliate", "module-affiliate"]);

const violations = [];

function fail(msg) {
  violations.push(msg);
}

function isExternal(href) {
  return /^(https?:|mailto:|data:|#)/i.test(href);
}

function stripAnchor(href) {
  const hash = href.indexOf("#");
  return hash >= 0 ? href.slice(0, hash) : href;
}

function pathExists(abs) {
  try {
    return existsSync(abs);
  } catch {
    return false;
  }
}

function isDir(abs) {
  try {
    return statSync(abs).isDirectory();
  } catch {
    return false;
  }
}

/** Discover live docs: root + docs (minus history) + package/deploy READMEs. */
function discoverLiveDocs(root) {
  const out = [];
  const add = (rel) => {
    const abs = join(root, rel);
    if (pathExists(abs)) out.push(rel.replace(/\\/g, "/"));
  };
  const walk = (relDir) => {
    const absDir = join(root, relDir);
    if (!isDir(absDir)) return;
    for (const ent of readdirSync(absDir, { withFileTypes: true })) {
      const rel = `${relDir}/${ent.name}`.replace(/\\/g, "/");
      if (ent.isDirectory()) {
        if (rel === "docs/archive" || rel === "docs/superpowers") continue;
        walk(rel);
      } else if (ent.name.endsWith(".md")) {
        out.push(rel);
      }
    }
  };

  for (const ent of readdirSync(root, { withFileTypes: true })) {
    if (ent.isFile() && ent.name.endsWith(".md")) out.push(ent.name);
  }
  walk("docs");
  add("docs/superpowers/README.md");
  walk("crates");
  add("bundles/README.md");
  add("deploy/README.md");
  add("examples/README.md");
  add(".github/PULL_REQUEST_TEMPLATE.md");
  for (const ent of readdirSync(join(root, "apps"), { withFileTypes: true })) {
    if (!ent.isDirectory()) continue;
    add(`apps/${ent.name}/README.md`);
  }
  add("apps/forge-admin/web/PRODUCT.md");
  add("apps/forge-admin/web/DESIGN.md");

  return [...new Set(out)].filter((rel) => pathExists(join(root, rel)));
}

/** Resolve `scripts/foo` (extensionless) to a real twin script. */
function resolveRepoPath(rootForResolve, candidate) {
  const direct = resolve(rootForResolve, candidate);
  if (pathExists(direct)) return direct;
  if (candidate.startsWith("scripts/") && !/\.[a-zA-Z0-9]+$/.test(candidate)) {
    for (const ext of [".mjs", ".cjs", ".js", ".ps1", ".sh"]) {
      const twin = resolve(rootForResolve, candidate + ext);
      if (pathExists(twin)) return twin;
    }
  }
  return direct;
}

function checkRepoPath(displayPath, raw, rootForResolve) {
  let cleaned = raw.trim().replace(/[.,;:]+$/, "");
  const candidate = cleaned.replace(/\\/g, "/");
  if (!candidate) return;

  if (candidate.includes("{")) {
    const m = candidate.match(/\{([^{}]+)\}/);
    if (m) {
      for (const alt of m[1].split(",")) {
        checkRepoPath(
          displayPath,
          candidate.replace(m[0], alt.trim()),
          rootForResolve,
        );
      }
      return;
    }
  }

  if (INTENTIONALLY_ABSENT_PATHS.has(candidate.replace(/\/+$/, ""))) return;

  // Only enforce repo-root-relative paths.
  if (
    !/^(apps|bundles|crates|deploy|docs|examples|scripts|proto|\.cursor)\//.test(
      candidate,
    ) &&
    !/^(AGENTS\.md|README\.md|CHANGELOG\.md|Cargo\.toml)$/.test(candidate)
  ) {
    return;
  }

  if (/^crates\/modules\/forge-module-/.test(candidate)) {
    fail(
      `${displayPath}: flat module path \`${cleaned}\` — use crates/modules/<kind>/forge-module-*`,
    );
    return;
  }

  const ensureInside = (abs) => {
    const normalizedRoot = normalize(rootForResolve + sep);
    return (
      normalize(abs + sep).startsWith(normalizedRoot) || abs === rootForResolve
    );
  };

  const checkExact = (value) => {
    const abs = resolveRepoPath(rootForResolve, value);
    if (!ensureInside(abs) || !pathExists(abs)) {
      fail(`${displayPath}: missing path \`${value}\``);
    }
  };

  const checkPrefix = (value) => {
    const wildcard = value.search(/[*<>]/);
    const prefix = wildcard >= 0 ? value.slice(0, wildcard) : value;
    const trimmed = prefix.replace(/[^/]*$/, "");
    const abs = resolve(rootForResolve, trimmed || ".");
    if (!ensureInside(abs) || !isDir(abs)) {
      fail(`${displayPath}: missing path prefix \`${trimmed || value}\``);
    }
  };

  if (candidate.includes("<kind>")) {
    for (const kind of MODULE_KINDS) {
      const expanded = candidate.replaceAll("<kind>", kind);
      if (/[*<>]/.test(expanded)) checkPrefix(expanded);
      else checkExact(expanded);
    }
    return;
  }

  if (candidate.includes("<name>") || candidate.includes("<crate>")) {
    checkPrefix(candidate);
    return;
  }

  if (/[*?<>]/.test(candidate)) {
    checkPrefix(candidate);
    return;
  }

  checkExact(candidate);
}

/** Package name -> directory, built lazily from Cargo.toml files. */
let packageMap = null;
function getPackageMap(root) {
  if (packageMap) return packageMap;
  const map = new Map();
  const skip = new Set(["target", "node_modules", ".git", "docs", "scripts"]);
  const walk = (dir) => {
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const ent of entries) {
      if (ent.isDirectory()) {
        if (skip.has(ent.name)) continue;
        walk(join(dir, ent.name));
      } else if (ent.name === "Cargo.toml") {
        const raw = readFileSync(join(dir, ent.name), "utf8");
        const m = raw.match(/^\s*name\s*=\s*"([^"]+)"/m);
        if (m) map.set(m[1], dir);
      }
    }
  };
  walk(root);
  packageMap = map;
  return map;
}

function checkCommands(displayPath, text, root) {
  const lineOf = (index) => text.slice(0, index).split("\n").length;
  const lines = text.split(/\r?\n/);

  lines.forEach((line, idx) => {
    const lineNo = idx + 1;

    // Scripts executed directly.
    const scriptRe =
      /(?:^|[\s`])(?:node|bash)\s+(scripts\/[\w./-]+\.(?:mjs|cjs|js|sh|ps1))|powershell(?:\.exe)?\s+-File\s+(scripts\/[\w./-]+\.ps1)/g;
    for (const m of line.matchAll(scriptRe)) {
      const script = m[1] || m[2];
      if (script && !pathExists(resolve(root, script))) {
        fail(`${displayPath}:${lineNo}: missing script \`${script}\``);
      }
    }

    // cargo test / cargo run packages (and --test targets).
    const cargoRe = /cargo\s+(?:test|run)\s+-p\s+([\w-]+)([^\n]*)/g;
    for (const m of line.matchAll(cargoRe)) {
      const pkg = m[1];
      if (pkg.includes("<")) continue;
      const pkgDir = getPackageMap(root).get(pkg);
      if (!pkgDir) {
        fail(`${displayPath}:${lineNo}: unknown cargo package \`${pkg}\``);
        continue;
      }
      const testMatch = m[2].match(/--test\s+([\w-]+)/);
      if (testMatch && !pathExists(join(pkgDir, "tests", `${testMatch[1]}.rs`))) {
        fail(
          `${displayPath}:${lineNo}: missing test target \`${testMatch[1]}\` in ${pkg}`,
        );
      }
    }

    // Deleted module features used as live instructions.
    if (!DELETION_DOC_FILES.has(displayPath) && !/deleted|removed|删除|移除/i.test(line)) {
      const featureMatch = line.match(/--features?\s+([^\s`]+)/);
      if (featureMatch) {
        for (const token of featureMatch[1].split(",")) {
          if (DELETED_FEATURES.has(token.trim())) {
            fail(
              `${displayPath}:${lineNo}: deleted feature \`${token.trim()}\` used as a live command`,
            );
          }
        }
      }
    }
  });
}

function checkMarkdownFile(absPath, displayPath, rootForResolve) {
  const text = readFileSync(absPath, "utf8");
  const baseDir = dirname(absPath);

  const LINK_RE = /\[([^\]]*)\]\(([^)]+)\)/g;
  let m;
  while ((m = LINK_RE.exec(text)) !== null) {
    const href = m[2].trim();
    if (!href || isExternal(href)) continue;
    const target = stripAnchor(href);
    if (!target) continue;
    const resolved = resolve(baseDir, target);
    if (!pathExists(resolved)) {
      fail(`${displayPath}: dead link → ${href}`);
    }
  }

  const BACKTICK_PATH_RE =
    /`((?:apps|bundles|crates|deploy|docs|examples|scripts|proto|\.cursor)[^`\n]*?)`/g;
  if (!HISTORICAL_PATH_FILES.has(displayPath)) {
    while ((m = BACKTICK_PATH_RE.exec(text)) !== null) {
      const raw = m[1].trim();
      if (!raw || raw.includes("\n") || raw.length > 220) continue;
      if (/\s/.test(raw)) continue;
      if (/^[a-z]+:\/\//i.test(raw)) continue;
      checkRepoPath(displayPath, raw, rootForResolve);
    }
    checkCommands(displayPath, text, rootForResolve);
  }
}

function runFixture(name) {
  const dir = join(FIXTURE_ROOT, name);
  if (!pathExists(dir) || !isDir(dir)) {
    console.error(`unknown fixture: ${name}`);
    console.error(
      `available: ${readdirSync(FIXTURE_ROOT)
        .filter((d) => isDir(join(FIXTURE_ROOT, d)))
        .join(", ")}`,
    );
    process.exit(2);
  }
  const docs = [];
  const walk = (d, prefix = "") => {
    for (const ent of readdirSync(d, { withFileTypes: true })) {
      const rel = prefix ? `${prefix}/${ent.name}` : ent.name;
      const abs = join(d, ent.name);
      if (ent.isDirectory()) walk(abs, rel);
      else if (ent.name.endsWith(".md")) docs.push({ abs, rel });
    }
  };
  walk(dir);
  for (const doc of docs) {
    checkMarkdownFile(doc.abs, `fixture:${name}/${doc.rel}`, dir);
  }
}

const args = process.argv.slice(2);
const fixtureIdx = args.indexOf("--fixture");
const fixtureName =
  fixtureIdx >= 0 && args[fixtureIdx + 1] ? args[fixtureIdx + 1] : null;

if (fixtureName) {
  runFixture(fixtureName);
} else {
  const docs = discoverLiveDocs(REPO_ROOT);
  for (const rel of docs) {
    checkMarkdownFile(join(REPO_ROOT, rel), rel, REPO_ROOT);
  }
  if (violations.length === 0) {
    console.log(`docs-link OK (${docs.length} live docs)`);
  }
}

if (violations.length > 0) {
  console.error("docs-link violations:");
  for (const v of violations) console.error(`  ${v}`);
  process.exit(1);
}
