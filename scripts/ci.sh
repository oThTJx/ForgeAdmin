#!/usr/bin/env bash
# Single CI gate used by every provider (Gitee Go / Jenkins / GitHub Actions).
# Requires: Rust toolchain (fmt+clippy), Node 20+, optional docker/pwsh.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== cargo fmt =="
cargo fmt --all --check

echo "== cargo clippy =="
cargo clippy --workspace --all-targets --all-features -- -D warnings

echo "== cargo test =="
cargo test --workspace --all-features

echo "== dependency edges =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-dep-edges.ps1
else
  echo "pwsh not found; skipping ADR-001 edge check"
fi

echo "== web lint + build =="
(
  cd apps/forge-admin/web
  npm ci --no-audit --no-fund
  npm run lint
  npm run build
)

echo "== compose config =="
if command -v docker >/dev/null 2>&1; then
  docker compose config >/dev/null
else
  echo "docker not found; skipping compose config"
fi

echo "== shell syntax =="
for f in scripts/*.sh; do
  bash -n "$f"
done

echo "CI OK"
