#!/usr/bin/env bash
# Single CI gate used by every provider (Gitee Go / Jenkins / GitHub Actions).
# Requires: Rust toolchain (fmt+clippy), Node 20+, jq; optional docker.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== platform baseline =="
bash scripts/check-platform-baseline.sh

echo "== cargo fmt =="
cargo fmt --all --check

echo "== cargo clippy =="
cargo clippy --workspace --all-targets --all-features -- -D warnings

echo "== foundation crates =="
cargo test -p forge-contracts -p forge-plugin-api -p forge-kernel -p forge-config -p forge-testkit
cargo check -p forge-admin-server

echo "== cargo test =="
cargo test --workspace --all-features

echo "== dependency edges =="
# Enforces PLATFORM-CONTRACTS.md edges (contracts / kernel / plugin-api bans).
# Prefer PowerShell when present (Windows agents); otherwise bash+jq twin for Linux CI.
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-dep-edges.ps1
  pwsh -NoProfile -File scripts/check-standards.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-dep-edges.ps1
  powershell -NoProfile -File scripts/check-standards.ps1
elif command -v jq >/dev/null 2>&1; then
  bash scripts/check-dep-edges.sh
  bash scripts/check-standards.sh
else
  echo "ADR-001 edge check requires pwsh/powershell or bash+jq" >&2
  exit 1
fi

echo "== optional PG integration =="
# Set FORGE_DATABASE_URL (and preferably a disposable DB) to exercise #[ignore] suites.
bash scripts/ci-pg.sh

echo "== frontend lint + build =="
corepack enable
corepack prepare pnpm@11.22.0 --activate
pnpm install --frozen-lockfile
pnpm --filter "./apps/forge-admin/**" run lint
pnpm --filter "./apps/forge-admin/**" run build
bash scripts/check-frontend-isolation.sh

echo "== compose config =="
if command -v docker >/dev/null 2>&1; then
  # Required vars for compose interpolation (values are CI placeholders only).
  POSTGRES_PASSWORD=ci-postgres-pass1 \
  REDIS_PASSWORD=ci-redis-pass1 \
  FORGE_ADMIN_PASSWORD=ci-admin-pass1 \
  FORGE_METRICS_TOKEN=ci-metrics-token1 \
  docker compose -f deploy/compose.yml config >/dev/null
else
  echo "docker not found; skipping compose config"
fi

echo "== golden-path smoke =="
if command -v curl >/dev/null 2>&1; then
  bash scripts/golden-path-smoke.sh
else
  echo "curl not found; skipping golden-path smoke" >&2
  exit 1
fi

echo "== shell syntax =="
for f in scripts/*.sh; do
  bash -n "$f"
done

echo "CI OK"
