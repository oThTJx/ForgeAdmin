#!/usr/bin/env bash
# Single CI gate used by every provider (Gitee Go / Jenkins / GitHub Actions).
# Requires: Rust toolchain (fmt+clippy), cargo-machete, Node 20+, jq; optional docker.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== platform baseline =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-platform-baseline.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-platform-baseline.ps1
else
  bash scripts/check-platform-baseline.sh
fi

echo "== supported versions =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-supported-versions.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-supported-versions.ps1
else
  bash scripts/check-supported-versions.sh
fi

echo "== canonical architecture =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-canonical-architecture.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-canonical-architecture.ps1
else
  bash scripts/check-canonical-architecture.sh
fi

echo "== cargo fmt =="
cargo fmt --all --check

echo "== cargo clippy =="
cargo clippy --workspace --all-targets --all-features -- -D warnings

echo "== unused dependencies =="
cargo machete --skip scripts/check-modules.fixtures --skip scripts/fixtures --skip scripts/ai-authoring

echo "== foundation crates =="
cargo test -p forge-contracts -p forge-kernel -p forge-compose
cargo check -p forge-admin-server
# SKU compile gate: a profile's [compile].features must equal the compiled features.
cargo test -p forge-admin-server --test profile_compile
cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/api-minimal/profile.toml --check-profile >/dev/null
cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/worker/profile.toml --role worker --check-profile >/dev/null

echo "== security audit self-test =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/security-audit.self-test.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/security-audit.self-test.ps1
else
  bash scripts/security-audit.self-test.sh
fi

echo "== security audit =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/security-audit.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/security-audit.ps1
else
  bash scripts/security-audit.sh
fi

echo "== performance / reliability baselines =="
cargo bench -p forge-bench --no-run
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/load-admin.ps1 -DryRun
  pwsh -NoProfile -File scripts/check-multi-instance.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/load-admin.ps1 -DryRun
  powershell -NoProfile -File scripts/check-multi-instance.ps1
else
  bash scripts/load-admin.sh --dry-run
  bash scripts/check-multi-instance.sh
fi

echo "== migrations =="
node scripts/check-migrations.mjs
# Code must not query a table no shipped migration creates (baseline-vs-chain
# parity cannot see it). The bad-table fixture proves the gate still fails.
node scripts/check-sql-tables.mjs
if node scripts/check-sql-tables.mjs --fixture bad-table; then
  echo "expected bad-table fixture to fail" >&2
  exit 1
fi
node scripts/check-sql-tables.mjs --fixture valid
node scripts/check-baseline-frozen.mjs
if [ -n "${FORGE_DATABASE_URL:-}" ]; then
  # Fresh database chain, baseline parity and N-1 upgrade, including RLS.
  cargo test -p forge-admin-server --test migrations_gate -- --nocapture
  # Product-scoped RLS against a non-superuser role (TenantProduct isolation).
  cargo test -p forge-admin-server --test rls_product_scope_pg -- --nocapture
  # Every tenant-owned table in the shipped chain is enforced or exempt.
  cargo test -p forge-admin-server --test rls_coverage_pg -- --nocapture
  # Negative control: an unclassified tenant table must fail the same gate.
  if FORGE_RLS_SELFTEST=uncovered cargo test -p forge-admin-server --test rls_coverage_pg -- --nocapture; then
    echo "rls_coverage_pg must fail on an uncovered tenant table" >&2
    exit 1
  fi
  # Integration-catalog consumer must not leak sibling product instances.
  cargo test -p forge-admin-server --test integration_catalog_product_scope -- --nocapture
else
  echo "skip: FORGE_DATABASE_URL is not set (PG migration gates)"
fi

echo "== data/auth conformance =="
cargo test -p forge-data -p forge-auth -p forge-admin-runtime -p forge-auth-oidc -p forge-auth-saml
cargo test -p forge-auth --test api_key --test totp --test webauthn --test invitation --test session_invalidation
cargo test -p forge-admin-runtime --test p0_security --test sql_safety
cargo check -p forge-admin-server

echo "== agent/background conformance =="
cargo test -p forge-agent --tests
cargo test -p forge-assistant --tests
cargo test -p forge-assistant --features postgres --test pg_agent_store
cargo test -p forge-obs-langfuse --test export
cargo test -p forge-conformance --test jobs --test agent --test observability
# PostgreSQL job/agent suites stay soft-skip unless FORGE_DATABASE_URL is set (ci-pg.sh).

echo "== admin schema drift =="
# Fail when regenerated Admin Stable v1 artifact differs from the committed file.
next_schema="apps/forge-admin/web/src/spec/admin-schema.next.json"
committed_schema="apps/forge-admin/web/src/spec/admin-schema.json"
cargo run -p forge-admin-server --bin export-admin-schema --features orders,crm -- "$next_schema"
if ! cmp -s "$next_schema" "$committed_schema"; then
  echo "admin-schema.json drift detected; regenerate and commit with checksum update:" >&2
  echo "  cargo run -p forge-admin-server --bin export-admin-schema -- $committed_schema" >&2
  diff -u "$committed_schema" "$next_schema" || true
  rm -f "$next_schema"
  exit 1
fi
rm -f "$next_schema"

echo "== cargo test =="
cargo test --workspace --all-features

echo "== docs links =="
node scripts/check-docs-links.mjs
if node scripts/check-docs-links.mjs --fixture dead-link; then
  echo "docs-link dead-link fixture must fail" >&2
  exit 1
fi
if node scripts/check-docs-links.mjs --fixture dead-command; then
  echo "docs-link dead-command fixture must fail" >&2
  exit 1
fi
node scripts/check-docs-links.mjs --fixture valid

echo "== docs metadata =="
node scripts/check-docs-meta.mjs

echo "== docs claims =="
node scripts/check-docs-claims.mjs
# overclaim fixture must detect banned phrases (exits 0 after hits; 1 if clean).
if ! node scripts/check-docs-claims.mjs --fixture overclaim; then
  echo "docs-claims overclaim fixture must detect" >&2
  exit 1
fi
node scripts/check-docs-claims.mjs --fixture valid

echo "== dependency edges =="
# Enforces the allowed-edge partial order in scripts/dep-edges.rules.json
# (PLATFORM-CONTRACTS.md is the authority; the rules file is the executable form).
# Prefer PowerShell when present (Windows agents); the .sh twin runs the same engine.
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-dep-edges.ps1
  pwsh -NoProfile -File scripts/check-standards.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-dep-edges.ps1
  powershell -NoProfile -File scripts/check-standards.ps1
elif command -v bash >/dev/null 2>&1; then
  bash scripts/check-dep-edges.sh
  bash scripts/check-standards.sh
else
  echo "ADR-001 edge check requires pwsh/powershell or bash" >&2
  exit 1
fi

echo "== PG integration =="
# CI / REQUIRE_PG=1 fail closed without FORGE_DATABASE_URL; local may soft-skip.
if [[ -n "${CI:-}" || -n "${GITHUB_ACTIONS:-}" ]]; then
  export REQUIRE_PG="${REQUIRE_PG:-1}"
fi
bash scripts/ci-pg.sh

echo "== frontend lint + build =="
corepack enable
corepack prepare pnpm@11.22.0 --activate
pnpm install --frozen-lockfile
pnpm --filter "./apps/forge-admin/**" run lint
pnpm --filter "./apps/forge-admin/**" run typecheck
pnpm --filter "./apps/forge-admin/**" run test
pnpm --filter "./apps/forge-admin/**" run build
pnpm --filter forge-admin-web run check:layers
node scripts/check-admin-frontends.mjs
# Missing menu component_key must fail closed (fixture exits 0 under --expect-fail).
node scripts/check-admin-frontends.mjs --expect-fail --root scripts/fixtures/admin-frontends-missing-key
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-frontend-isolation.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-frontend-isolation.ps1
else
  bash scripts/check-frontend-isolation.sh
fi

echo "== module table =="
node scripts/check-modules.mjs
if node scripts/check-modules.mjs --fixture missing-feature; then
  echo "expected missing-feature fixture to fail" >&2
  exit 1
fi
if node scripts/check-modules.mjs --fixture missing-crate; then
  echo "expected missing-crate fixture to fail" >&2
  exit 1
fi
if node scripts/check-modules.mjs --fixture unknown-bundle-module; then
  echo "expected unknown-bundle-module fixture to fail" >&2
  exit 1
fi
node scripts/check-modules.mjs --fixture valid

echo "== module registry matrix =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-registry-matrix.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-registry-matrix.ps1
else
  bash scripts/check-registry-matrix.sh
fi

echo "== module strip matrix =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-strip-matrix.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-strip-matrix.ps1
else
  bash scripts/check-strip-matrix.sh
fi

echo "== compose config =="
if command -v docker >/dev/null 2>&1; then
  # Required vars for compose interpolation (values are CI placeholders only).
  POSTGRES_PASSWORD=ci-postgres-pass1 \
  REDIS_PASSWORD=ci-redis-pass1 \
  FORGE_ADMIN_PASSWORD=ci-admin-pass1 \
  FORGE_METRICS_TOKEN=ci-metrics-token1 \
  docker compose -f deploy/compose.yml config >/dev/null
  echo "== admin image --check-profile =="
  bash scripts/check-admin-image.sh
else
  echo "docker not found; skipping compose config / check-admin-image"
fi

echo "== golden-path smoke =="
if command -v curl >/dev/null 2>&1; then
  bash scripts/golden-path-smoke.sh
else
  echo "curl not found; skipping golden-path smoke" >&2
  exit 1
fi

echo "== foundation acceptance (focused) =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/e2e-platform-foundation.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/e2e-platform-foundation.ps1
else
  bash scripts/e2e-platform-foundation.sh
fi

echo "== shell syntax =="
for f in scripts/*.sh; do
  bash -n "$f"
done

if [ "${REQUIRE_BACKUP:-0}" = "1" ]; then
  echo "== backup/restore rehearsal (Task 33 / Plan D D6) =="
  if command -v pwsh >/dev/null 2>&1; then
    SKIP_BOOT="${SKIP_BOOT:-0}" pwsh -NoProfile -File scripts/backup-restore.ps1 -Apply
  elif command -v powershell >/dev/null 2>&1; then
    SKIP_BOOT="${SKIP_BOOT:-0}" powershell -NoProfile -File scripts/backup-restore.ps1 -Apply
  else
    SKIP_BOOT="${SKIP_BOOT:-0}" bash scripts/backup-restore.sh --apply
  fi
fi

echo "CI OK"
