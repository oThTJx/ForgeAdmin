#!/usr/bin/env node
/**
 * Live-doc link / path honesty gate.
 *
 * Fails on:
 *   - dead relative Markdown links
 *   - backticked repo-relative paths that do not exist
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

/** Live docs that must stay honest. Archive / future plans are excluded. */
const LIVE_ALLOWLIST = [
  "README.md",
  "AGENTS.md",
  "CONTRIBUTING.md",
  "SECURITY.md",
  "docs/README.md",
  "docs/GETTING-STARTED.md",
  "docs/CONFIGURATION.md",
  "docs/USER-GUIDE.md",
  "docs/TROUBLESHOOTING.md",
  "docs/TESTING.md",
  "docs/AI-PLATFORM.md",
  "docs/AI-COLLABORATION.md",
  "docs/STANDARDS.md",
  "docs/AUTHORING.md",
  "docs/MODULE-AUTHORING.md",
  "docs/ARCHITECTURE.md",
  "docs/APPLICATION-LAYOUT.md",
  "docs/PLATFORM-CONTRACTS.md",
  "docs/CONTRACT-EVOLUTION.md",
  "docs/STABILITY.md",
  "docs/UPGRADING.md",
  "docs/SUPPORTED-VERSIONS.md",
  "docs/ROADMAP.md",
  "docs/RELEASE.md",
  "docs/FRONTENDS.md",
  "docs/security/THREAT-MODEL.md",
  "docs/security/SECURITY-REVIEW.md",
  "docs/ops/AUDIT-CONSISTENCY.md",
  "docs/ops/BACKUP.md",
  "docs/ops/DASHBOARDS.md",
  "docs/ops/ENTERPRISE-AUTH.md",
  "docs/ops/INTEGRATIONS.md",
  "docs/ops/MULTI-TENANCY.md",
  "docs/ops/OPENAPI-CLIENTS.md",
  "docs/ops/RUNBOOKS.md",
  "docs/ops/SEARCH.md",
  "docs/ops/WORKFLOW-TEMPORAL.md",
  "docs/kb/faq-public.md",
  "docs/kb/sop-operator.md",
  "docs/superpowers/README.md",
  "apps/forge-admin/README.md",
  "deploy/README.md",
  ".github/PULL_REQUEST_TEMPLATE.md",
];

const args = process.argv.slice(2);
const fixtureIdx = args.indexOf("--fixture");
const fixtureName =
  fixtureIdx >= 0 && args[fixtureIdx + 1] ? args[fixtureIdx + 1] : null;

const LINK_RE = /\[([^\]]*)\]\(([^)]+)\)/g;
const BACKTICK_PATH_RE =
  /`((?:apps|bundles|crates|deploy|docs|examples|scripts|proto|\.cursor|AGENTS\.md|README\.md|CHANGELOG\.md|Cargo\.toml)[^`]*?)`/g;

/** Normative docs intentionally name forbidden package trees to explain what must not exist. */
const INTENTIONALLY_ABSENT_PATHS = new Set([
  "crates/capabilities",
  "crates/plugins",
  "crates/extensions",
]);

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

function looksLikeRepoPath(text) {
  if (!text || text.includes("\n") || text.length > 220) return false;
  if (/\s/.test(text)) return false;
  if (/^[a-z]+:\/\//i.test(text)) return false;
  // Skip globs / placeholders (`forge-module-*`, `apps/<name>/`, `ui-*.mjs`).
  if (/[*?<>]/.test(text)) return false;
  // Skip pure commands / flags without a path-ish shape.
  if (text.startsWith("-")) return false;
  if (!/[./\\]/.test(text) && !text.endsWith(".md") && !text.endsWith(".toml")) {
    return false;
  }
  // Skip shell snippets that start with a verb-like token.
  if (/^(cargo|pnpm|npm|node|bash|powershell|pwsh|docker|git|curl)\b/.test(text)) {
    return false;
  }
  return true;
}

/** Resolve a repo path; allow extensionless `scripts/foo` twin scripts. */
function resolveRepoPath(rootForResolve, candidate) {
  const direct = resolve(rootForResolve, candidate);
  if (pathExists(direct)) return direct;
  if (candidate.startsWith("scripts/") && !/\.[a-zA-Z0-9]+$/.test(candidate)) {
    for (const ext of [".ps1", ".sh", ".mjs", ".js"]) {
      const twin = resolve(rootForResolve, candidate + ext);
      if (pathExists(twin)) return twin;
    }
  }
  return direct;
}

function checkMarkdownFile(absPath, displayPath, rootForResolve) {
  const text = readFileSync(absPath, "utf8");
  const baseDir = dirname(absPath);

  let m;
  LINK_RE.lastIndex = 0;
  while ((m = LINK_RE.exec(text)) !== null) {
    const href = m[2].trim();
    if (!href || isExternal(href)) continue;
    const target = stripAnchor(href);
    if (!target) continue; // pure #anchor
    const resolved = resolve(baseDir, target);
    if (!pathExists(resolved)) {
      fail(`${displayPath}: dead link → ${href}`);
    }
  }

  BACKTICK_PATH_RE.lastIndex = 0;
  while ((m = BACKTICK_PATH_RE.exec(text)) !== null) {
    const raw = m[1].trim();
    if (!looksLikeRepoPath(raw)) continue;
    // Strip trailing punctuation sometimes left inside backticks.
    const cleaned = raw.replace(/[.,;:]+$/, "");
    const candidate = cleaned.replace(/\\/g, "/");
    if (INTENTIONALLY_ABSENT_PATHS.has(candidate.replace(/\/+$/, ""))) {
      continue;
    }
    // Only enforce repo-root-relative paths (not `src/foo` relative to a package).
    if (
      !/^(apps|bundles|crates|deploy|docs|examples|scripts|proto|\.cursor)\//.test(
        candidate,
      ) &&
      !/^(AGENTS\.md|README\.md|CHANGELOG\.md|Cargo\.toml)$/.test(candidate)
    ) {
      continue;
    }
    const resolved = resolveRepoPath(rootForResolve, candidate);
    const normalizedRoot = normalize(rootForResolve + sep);
    if (!normalize(resolved + sep).startsWith(normalizedRoot) && resolved !== rootForResolve) {
      // Path escaped fixture/repo root — treat as missing.
      fail(`${displayPath}: missing path \`${cleaned}\``);
      continue;
    }
    if (!pathExists(resolved)) {
      fail(`${displayPath}: missing path \`${cleaned}\``);
    }
  }
}

function runAllowlist(root) {
  for (const rel of LIVE_ALLOWLIST) {
    const abs = join(root, rel);
    if (!pathExists(abs)) {
      fail(`missing live doc: ${rel}`);
      continue;
    }
    checkMarkdownFile(abs, rel, root);
  }
}

function runFixture(name) {
  const dir = join(FIXTURE_ROOT, name);
  if (!pathExists(dir) || !statSync(dir).isDirectory()) {
    console.error(`unknown fixture: ${name}`);
    console.error(
      `available: ${readdirSync(FIXTURE_ROOT)
        .filter((d) => statSync(join(FIXTURE_ROOT, d)).isDirectory())
        .join(", ")}`,
    );
    process.exit(2);
  }
  // Fixture trees mirror the allowlist paths under the fixture root.
  for (const rel of LIVE_ALLOWLIST) {
    const abs = join(dir, rel);
    if (!pathExists(abs)) continue; // fixtures may ship a subset
    checkMarkdownFile(abs, `fixture:${name}/${rel}`, dir);
  }
  // Also scan any .md under the fixture root that is not in allowlist layout.
  function walk(d, prefix = "") {
    for (const ent of readdirSync(d, { withFileTypes: true })) {
      const rel = prefix ? `${prefix}/${ent.name}` : ent.name;
      const abs = join(d, ent.name);
      if (ent.isDirectory()) walk(abs, rel);
      else if (ent.name.endsWith(".md") && !LIVE_ALLOWLIST.includes(rel.replace(/\\/g, "/"))) {
        checkMarkdownFile(abs, `fixture:${name}/${rel}`, dir);
      }
    }
  }
  walk(dir);
}

if (fixtureName) {
  runFixture(fixtureName);
} else {
  runAllowlist(REPO_ROOT);
}

if (violations.length > 0) {
  console.error("docs-link violations:");
  for (const v of violations) console.error(`  ${v}`);
  process.exit(1);
}

console.log(
  fixtureName
    ? `docs-link fixture OK: ${fixtureName}`
    : `docs-link OK (${LIVE_ALLOWLIST.length} live docs)`,
);
