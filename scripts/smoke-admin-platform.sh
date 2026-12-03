#!/usr/bin/env bash
# Platform-level Admin smoke without requiring a live Postgres product boot.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== admin schema artifact =="
test -f apps/forge-admin/web/src/spec/admin-schema.json

echo "== admin runtime focused suites =="
cargo test -q -p forge-admin-runtime --test meta --test actions --test relations

echo "== frontend isolation =="
if command -v pwsh >/dev/null 2>&1; then
  pwsh -NoProfile -File scripts/check-frontend-isolation.ps1
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -File scripts/check-frontend-isolation.ps1
else
  bash scripts/check-frontend-isolation.sh
fi

echo "== forge-admin-server check =="
cargo check -q -p forge-admin-server

echo "smoke-admin-platform OK"
