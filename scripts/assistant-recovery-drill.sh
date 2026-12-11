#!/usr/bin/env bash
# Assistant recovery drill (Plan D Task D4).
# Dry-run runs the memory recovery test; full PG path needs FORGE_DATABASE_URL.
set -euo pipefail
cd "$(dirname "$0")/.."

DRY_RUN=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
  esac
done

echo "== assistant recovery test =="
cargo test -p forge-module-assistant --test recovery recovery_resumes_after_owner_drop -- --nocapture

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "assistant-recovery-drill dry-run OK (memory owner-drop proof)"
  exit 0
fi

if [[ -z "${FORGE_DATABASE_URL:-}" ]]; then
  echo "no FORGE_DATABASE_URL; skipping process-level PG drill (memory proof already ran)"
  echo "assistant-recovery-drill OK"
  exit 0
fi

echo "== PG-backed recovery path available =="
cargo test -p forge-module-assistant --test recovery -- --nocapture
echo "assistant-recovery-drill OK"
