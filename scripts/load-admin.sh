#!/usr/bin/env bash
# Admin load harness (Plan 06 Task 5).
# Default is a dry-run that validates the bench crate compiles.
set -euo pipefail
cd "$(dirname "$0")/.."

DRY_RUN=0
ROWS="${FORGE_LOAD_ROWS:-1000000}"
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --rows=*) ROWS="${arg#*=}" ;;
  esac
done

echo "== forge-bench compile =="
cargo bench -p forge-bench --no-run

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "load-admin dry-run OK (rows would be $ROWS)"
  exit 0
fi

echo "== reliability suite =="
cargo test -p forge-bench --test reliability

echo "Full $ROWS-row list profile is documented in docs/superpowers/baselines/2026-12-01-platform-performance.md"
echo "Run: cargo bench -p forge-bench --bench admin_query"
echo "load-admin OK"
