#!/usr/bin/env bash
# Assistant load harness (Plan D Task D3).
# Dry-run compiles the assistant_turn bench without a database.
set -euo pipefail
cd "$(dirname "$0")/.."

DRY_RUN=0
CONVERSATIONS="${FORGE_LOAD_CONVERSATIONS:-4}"
TURNS="${FORGE_LOAD_TURNS:-5}"
USE_PG=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --pg) USE_PG=1 ;;
    --conversations=*) CONVERSATIONS="${arg#*=}" ;;
    --turns=*) TURNS="${arg#*=}" ;;
  esac
done

echo "== forge-bench assistant_turn compile =="
cargo bench -p forge-bench --bench assistant_turn --no-run

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "load-assistant dry-run OK (conversations=$CONVERSATIONS turns=$TURNS pg=$USE_PG)"
  if [[ "$USE_PG" -eq 1 ]]; then
    echo "note: --pg is reserved; dry-run does not open Postgres"
  fi
  exit 0
fi

if [[ "${FORGE_LOAD_ALLOW:-}" != "1" ]]; then
  echo "refusing full load run: set FORGE_LOAD_ALLOW=1 (use --dry-run to compile only)" >&2
  exit 2
fi

if [[ "$USE_PG" -eq 1 ]]; then
  if [[ -z "${FORGE_DATABASE_URL:-}" ]]; then
    echo "refusing --pg without FORGE_DATABASE_URL" >&2
    exit 2
  fi
  echo "refusing --pg: Postgres-backed load path is not wired yet (bench remains in-memory)" >&2
  echo "unset --pg for the in-memory assistant_turn bench, or keep --dry-run" >&2
  exit 2
fi

echo "== assistant_turn bench =="
cargo bench -p forge-bench --bench assistant_turn -- --quick
echo "{\"conversations\":$CONVERSATIONS,\"turns_each\":$TURNS,\"pg\":false,\"store\":\"memory\",\"status\":\"bench_completed\"}"
echo "load-assistant OK"
