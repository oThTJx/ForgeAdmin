#!/usr/bin/env bash
# Multi-instance / concurrency reliability gate (Plan 06 Task 5).
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== forge-bench reliability =="
cargo test -p forge-bench --test reliability

echo "== jobs unique / lease conformance =="
cargo test -p forge-jobs --lib unique -- --nocapture 2>/dev/null || \
  cargo test -p forge-jobs -- unique

echo "== auth session invalidation =="
cargo test -p forge-auth --test session_invalidation

echo "check-multi-instance OK"
