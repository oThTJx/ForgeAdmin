#!/usr/bin/env node
/**
 * Docs claim honesty gate — ban phrases that overstate shipped product state.
 *
 * Usage:
 *   node scripts/check-docs-claims.mjs
 *   node scripts/check-docs-claims.mjs --fixture overclaim
 *   node scripts/check-docs-claims.mjs --fixture saas-tenant-overclaim
 *   node scripts/check-docs-claims.mjs --fixture always-seeded-overclaim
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
  "docs/STANDARDS.md",
  "docs/STABILITY.md",
  "docs/FRONTENDS.md",
  "docs/AI-COLLABORATION.md",
  "AGENTS.md",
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
    re: /full\s+WebAuthn\s+L2/i,
    reason: "Platform ships scoped ES256 Admin MFA, not full WebAuthn L2",
  },
  {
    re: /login\s+assertion\s+follows/i,
    reason: "Login assertion shipped — remove stale deferral copy",
  },
  {
    re: /WebAuthn\s+MFA\s+is\s+(production[- ]ready|complete)\b/i,
    reason: "Prefer scoped Stable wording; do not claim unrestricted production MFA",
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
  {
    re: /full\s+SaaS\s+multi-?tenancy\s+is\s+(complete|production[- ]ready|default)/i,
    reason: "Attribute tenant mode is optional; full SaaS tenancy is not the default product path",
  },
  {
    re: /zero[- ]config\s+production\s+deployment/i,
    reason: "Production requires explicit secrets and profile configuration",
  },
];

/** Fixture names that must produce at least one ban hit. */
const EXPECT_FAIL_FIXTURES = new Set([
  "overclaim",
  "saas-tenant-overclaim",
  "always-seeded-overclaim",
  "webauthn-l2-overclaim",
]);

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
  const runRoot = join(FIXTURE_ROOT, ".run");
  rmSync(runRoot, { recursive: true, force: true });
  mkdirSync(runRoot, { recursive: true });
  mkdirSync(FIXTURE_ROOT, { recursive: true });

  const write = (file, body) => {
    // Ephemeral only — never leave overclaim junk in the tracked fixtures dir.
    writeFileSync(join(runRoot, file), body);
    return scan([file], runRoot);
  };

  if (name === "overclaim") {
    return write(
      "bad.md",
      "WebAuthn MFA is production-ready for all tenants.\n",
    );
  }
  if (name === "saas-tenant-overclaim") {
    return write(
      "saas-tenant-overclaim.md",
      "# Bad\nFull SaaS multi-tenancy is production-ready.\n",
    );
  }
  if (name === "always-seeded-overclaim") {
    return write(
      "always-seeded-overclaim.md",
      "# Bad\nSample orders rows are always seeded.\n",
    );
  }
  if (name === "valid") {
    return write(
      "ok.md",
      "WebAuthn Admin login MFA is Stable (scoped): ES256, origin-bound; not unrestricted production MFA.\n",
    );
  }
  if (name === "webauthn-l2-overclaim") {
    return write(
      "webauthn-l2-overclaim.md",
      "# Bad\nFull WebAuthn L2 attestation is supported for every RP.\n",
    );
  }
  if (name === "ok-tenant") {
    return write(
      "ok-tenant.md",
      "Attribute tenant mode is optional; enable FORGE_TENANT_MODE=required for host samples.\n",
    );
  }
  throw new Error(`unknown fixture: ${name}`);
}

const hits = fixtureName
  ? runFixture(fixtureName)
  : scan(LIVE_ALLOWLIST, REPO_ROOT);

if (fixtureName && EXPECT_FAIL_FIXTURES.has(fixtureName)) {
  if (hits.length === 0) {
    console.error(`expected ${fixtureName} fixture to fail`);
    process.exit(1);
  }
  console.log(`fixture ${fixtureName} detected ${hits.length} claim(s)`);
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
