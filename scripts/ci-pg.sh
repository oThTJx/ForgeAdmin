#!/usr/bin/env bash
# Optional Postgres integration tests (ignored by default).
# Requires: FORGE_DATABASE_URL
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -z "${FORGE_DATABASE_URL:-}" ]]; then
  echo "FORGE_DATABASE_URL unset; skipping PG integration tests"
  exit 0
fi

echo "== cargo test (ignored PG suites) =="
cargo test -p forge-admin-runtime --features postgres -- --ignored
cargo test -p forge-auth --features postgres -- --ignored
cargo test -p forge-data-postgres -- --ignored
cargo test -p forge-jobs --features postgres -- --ignored
cargo test -p forge-plugin-system --features postgres -- --ignored

echo "PG integration OK"
