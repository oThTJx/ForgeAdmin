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
 *   node scripts/check-docs-claims.mjs --require-series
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
  "PRODUCT.md",
  "docs/README.md",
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
  "docs/ARCHITECTURE.md",
  "docs/APPLICATION-LAYOUT.md",
  "docs/PLATFORM-CONTRACTS.md",
  "docs/CONTRACT-EVOLUTION.md",
  "docs/AUTHORING.md",
  "docs/MODULE-AUTHORING.md",
  "docs/DOMAIN-STRUCTURE.md",
  "docs/MIGRATIONS.md",
  "docs/COMMERCE.md",
  "docs/CMS.md",
  "docs/DISTRIBUTION.md",
  "docs/RELEASE.md",
  "docs/SUPPORTED-VERSIONS.md",
  "docs/UPGRADING.md",
  "docs/ADR/README.md",
  "docs/ADR/021-module-bundle-profile.md",
  "docs/ADR/022-contribution-contract-metadata.md",
  "docs/ADR/023-module-api-surface.md",
  "docs/ADR/024-host-thinness-budget.md",
  "docs/ADR/025-rust-native-runtime-boundaries.md",
  "docs/ADR/026-ai-model-gateway.md",
  "docs/ADR/027-payment-architecture.md",
  "docs/ADR/028-rbac-role-model.md",
  "docs/ADR/029-member-authenticated-route-class.md",
  "docs/ADR/030-module-kind-and-app-scope.md",
  "docs/ADR/031-foundational-multi-tenancy.md",
  "docs/ADR/032-distribution-commission-policy.md",
  "docs/ADR/033-versioned-migrations.md",
  "docs/security/THREAT-MODEL.md",
  "docs/security/SECURITY-REVIEW.md",
  "docs/ops/BACKUP.md",
  "docs/ops/DASHBOARDS.md",
  "docs/ops/RUNBOOKS.md",
  "docs/ops/AI-MODEL-GATEWAY.md",
  "docs/ops/ENTERPRISE-AUTH.md",
  "docs/ops/INTEGRATIONS.md",
  "docs/ops/MULTI-TENANCY.md",
  "docs/ops/AUDIT-CONSISTENCY.md",
  "docs/ops/OPENAPI-CLIENTS.md",
  "docs/ops/SEARCH.md",
  "docs/ops/WORKFLOW-TEMPORAL.md",
  "apps/forge-admin/README.md",
  "deploy/README.md",
  "bundles/README.md",
  "docs/superpowers/README.md",
];

/** Ops docs that may name Prometheus series; must ⊆ metrics.rs. */
const METRIC_DOC_FILES = [
  "docs/ops/DASHBOARDS.md",
  "docs/ops/RUNBOOKS.md",
  "docs/ops/AI-MODEL-GATEWAY.md",
];

const METRICS_RS = "crates/adapters/forge-web-axum/src/metrics.rs";
const METRIC_NAME_RE = /\bforge_[a-z][a-z0-9_]*\b/g;
const METRIC_BASE_SUFFIXES = ["_bucket", "_sum", "_count", "_created"];
/** Only these families are Prometheus series in metrics.rs (ignore forge_ai_* tables). */
const METRIC_PREFIXES = [
  "forge_process_",
  "forge_http_",
  "forge_capability_",
  "forge_domain_",
  "forge_jobs_",
  "forge_assistant_",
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
    reason:
      "Tenant is a mandatory dimension (single|multi); do not claim full SaaS multi-tenancy is the default product path",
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

/** Series that release gates must find in metrics.rs (Plan D Task D5). */
const REQUIRED_SERIES = [
  "forge_assistant_turn_total",
  "forge_assistant_ttft_seconds",
  "forge_assistant_event_total",
  "forge_assistant_approval_wait_seconds",
  "forge_assistant_recovery_total",
  "forge_assistant_terminal_total",
  "forge_assistant_terminal_duplicate_total",
  "forge_assistant_cost_micros_total",
];

const args = process.argv.slice(2);
const fixtureIdx = args.indexOf("--fixture");
const fixtureName =
  fixtureIdx >= 0 && args[fixtureIdx + 1] ? args[fixtureIdx + 1] : null;
const requireSeries = args.includes("--require-series");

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

/** Normalize histogram child names to the base series declared in code. */
function metricBaseName(name) {
  let base = name;
  for (const suffix of METRIC_BASE_SUFFIXES) {
    if (base.endsWith(suffix)) {
      base = base.slice(0, -suffix.length);
      break;
    }
  }
  return base;
}

function isMetricFamily(name) {
  return METRIC_PREFIXES.some((prefix) => name.startsWith(prefix));
}

function extractMetricNames(text) {
  const found = new Set();
  // Docs often write `forge_foo_*` for a family; strip the wildcard marker.
  const normalized = text.replace(/\b(forge_[a-z][a-z0-9_]*?)_\*/g, "$1");
  for (const match of normalized.matchAll(METRIC_NAME_RE)) {
    const base = metricBaseName(match[0]).replace(/_+$/, "");
    if (base && isMetricFamily(base)) {
      found.add(base);
    }
  }
  return found;
}

function declaredMetrics(root) {
  const abs = join(root, METRICS_RS);
  if (!existsSync(abs)) {
    return { ok: false, reason: `missing ${METRICS_RS}`, names: new Set() };
  }
  return { ok: true, reason: null, names: extractMetricNames(readFileSync(abs, "utf8")) };
}

function metricDeclared(name, declared) {
  if (declared.has(name)) {
    return true;
  }
  // Family shorthand: `forge_assistant` covers `forge_assistant_*` series.
  for (const series of declared) {
    if (series.startsWith(`${name}_`)) {
      return true;
    }
  }
  return false;
}

function scanMetricClaims(root) {
  const declared = declaredMetrics(root);
  if (!declared.ok) {
    return [{ file: METRICS_RS, reason: declared.reason }];
  }
  const hits = [];
  for (const rel of METRIC_DOC_FILES) {
    const abs = join(root, rel);
    if (!existsSync(abs)) {
      hits.push({ file: rel, reason: "missing metric-claim doc" });
      continue;
    }
    const used = extractMetricNames(readFileSync(abs, "utf8"));
    for (const name of used) {
      if (!metricDeclared(name, declared.names)) {
        hits.push({
          file: rel,
          reason: `metric ${name} is not declared in ${METRICS_RS}`,
        });
      }
    }
  }
  return hits;
}

function runFixture(name) {
  const runRoot = join(FIXTURE_ROOT, ".run");
  mkdirSync(FIXTURE_ROOT, { recursive: true });
  rmSync(runRoot, { recursive: true, force: true });
  mkdirSync(runRoot, { recursive: true });

  try {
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
        "Tenant is mandatory (ADR-031): FORGE_TENANT_MODE=single pins default; multi requires a session tenant. Host IT samples use multi.\n",
      );
    }
    throw new Error(`unknown fixture: ${name}`);
  } finally {
    rmSync(runRoot, { recursive: true, force: true });
  }
}

function missingRequiredSeries(root) {
  const declared = declaredMetrics(root);
  if (!declared.ok) {
    return [{ file: METRICS_RS, reason: declared.reason }];
  }
  const missing = [];
  for (const name of REQUIRED_SERIES) {
    if (!metricDeclared(name, declared.names)) {
      missing.push({
        file: METRICS_RS,
        reason: `required series ${name} is absent`,
      });
    }
  }
  return missing;
}

if (requireSeries) {
  const missing = missingRequiredSeries(REPO_ROOT);
  if (missing.length > 0) {
    for (const h of missing) {
      console.error(`${h.file}: ${h.reason}`);
    }
    process.exit(1);
  }
  console.log(
    `required series ok (${REQUIRED_SERIES.length}; includes forge_assistant_ttft_seconds)`,
  );
  if (!fixtureName) {
    process.exit(0);
  }
}

const hits = fixtureName
  ? runFixture(fixtureName)
  : [...scan(LIVE_ALLOWLIST, REPO_ROOT), ...scanMetricClaims(REPO_ROOT)];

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
    : `docs claims ok (${LIVE_ALLOWLIST.length} files; metrics ⊆ ${METRICS_RS})`,
);
