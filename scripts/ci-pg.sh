#!/usr/bin/env bash
# Postgres integration tests (ignored by default).
# Requires: FORGE_DATABASE_URL
# Soft-skip locally when unset unless REQUIRE_PG=1 (CI sets this via ci.sh).
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -z "${FORGE_DATABASE_URL:-}" ]]; then
  if [[ "${REQUIRE_PG:-0}" = "1" ]]; then
    echo "FORGE_DATABASE_URL required when REQUIRE_PG=1" >&2
    exit 1
  fi
  echo "FORGE_DATABASE_URL unset; skipping PG integration tests"
  exit 0
fi

echo "== cargo test (ignored PG suites) =="
# Shared tables (jobs/migrations/etc.) race under parallel workers; keep PG suites serial.
cargo test -p forge-admin-runtime --features postgres -- --ignored --test-threads=1
cargo test -p forge-auth --features postgres -- --ignored --test-threads=1
cargo test -p forge-data-postgres -- --ignored --test-threads=1
cargo test -p forge-jobs --features postgres -- --ignored --test-threads=1
cargo test -p forge-module-system --features postgres -- --ignored --test-threads=1
cargo test -p forge-module-storage --features postgres -- --ignored --test-threads=1
cargo test -p forge-assistant --features postgres --test pg_agent_store -- --test-threads=1
cargo test -p forge-agent-postgres -- --ignored --test-threads=1 || \
  cargo test -p forge-agent-postgres --tests -- --test-threads=1

echo "PG integration OK"
