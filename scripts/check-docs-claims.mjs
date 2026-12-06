#!/usr/bin/env node
/**
 * Docs claim honesty gate — ban phrases that overstate shipped product state.
 *
 * Usage:
 *   node scripts/check-docs-claims.mjs
 *   node scripts/check-docs-claims.mjs --fixture overclaim
 *   node scripts/check-docs-claims.mjs --fixture valid
 */
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");
const FIXTURE_ROOT = join(__dirname, "check-docs-claims.fixtures");

/** Live docs scanned for banned overclaims. */
const LIVE_ALLOWLIST = [
  "README.md",
  "docs/GETTING-STARTED.md",
  "docs/CONFIGURATION.md",
  "docs/USER-GUIDE.md",
  "docs/TESTING.md",
  "docs/AI-PLATFORM.md",
  "docs/ROADMAP.md",
  "docs/ops/BACKUP.md",
  "docs/ops/ENTERPRISE-AUTH.md",
  "docs/ops/INTEGRATIONS.md",
  "docs/ops/MULTI-TENANCY.md",
  "bundles/README.md",
];

/**
 * Ban list: regex → reason. Keep narrow; false positives hurt more than misses.
 * Fixtures under scripts/check-docs-claims.fixtures exercise the gate.
 */
const BANNED = [
  {
    re: /WebAuthn\s+MFA\s+is\s+(production[- ]ready|stable|complete)/i,
    reason: "WebAuthn login assertion is Beta / partial — do not claim production MFA",
  },
  {
    re: /FORGE_SEED_SAMPLES[^\n]{0,40}default\s+on/i,
    reason: "Sample seeders default OFF (`FORGE_SEED_SAMPLES=0`)",
  },
  {
    re: /sample\s+(orders?|crm)\s+rows?\s+are\s+always\s+seeded/i,
    reason: "Demo sample rows require FORGE_SEED_SAMPLES=1",
  },
  {
    re: /payment\s+webhooks?\s+always\s+settle\s+orders?\s+in\s+production/i,
    reason: "Payment settlement is dry-run gated; do not claim always-on production settle",
  },
];

const args = process.argv.slice(2);
const fixtureIdx = args.indexOf("--fixture");
const fixtureName =
  fixtureIdx >= 0 && args[fixtureIdx + 1] ? args[fixtureIdx + 1] : null;

function scan(files, root) {
  const hits = [];
  for (const rel of files) {
    const abs = join(root, rel);
    if (!existsSync(abs)) {
      hits.push({ file: rel, reason: "missing allowlisted doc" });
      continue;
    }
    const text = readFileSync(abs, "utf8");
    for (const rule of BANNED) {
      if (rule.re.test(text)) {
        hits.push({ file: rel, reason: rule.reason });
      }
    }
  }
  return hits;
}

function runFixture(name) {
  rmSync(FIXTURE_ROOT, { recursive: true, force: true });
  mkdirSync(FIXTURE_ROOT, { recursive: true });
  if (name === "overclaim") {
    writeFileSync(
      join(FIXTURE_ROOT, "bad.md"),
      "WebAuthn MFA is production-ready for all tenants.\n",
    );
    return scan(["bad.md"], FIXTURE_ROOT);
  }
  if (name === "valid") {
    writeFileSync(
      join(FIXTURE_ROOT, "ok.md"),
      "WebAuthn is beta: Profile soft enroll on loopback; login assertion follows.\n",
    );
    return scan(["ok.md"], FIXTURE_ROOT);
  }
  throw new Error(`unknown fixture: ${name}`);
}

const hits = fixtureName
  ? runFixture(fixtureName)
  : scan(LIVE_ALLOWLIST, REPO_ROOT);

if (fixtureName === "overclaim") {
  if (hits.length === 0) {
    console.error("expected overclaim fixture to fail");
    process.exit(1);
  }
  console.log(`fixture overclaim detected ${hits.length} claim(s)`);
  process.exit(0);
}

if (hits.length > 0) {
  for (const h of hits) {
    console.error(`${h.file}: ${h.reason}`);
  }
  process.exit(1);
}

console.log(
  fixtureName
    ? `fixture ${fixtureName} ok`
    : `docs claims ok (${LIVE_ALLOWLIST.length} files)`,
);
