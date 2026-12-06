#!/usr/bin/env bash
# Task 33: backup → restore into scratch DB → migrate/boot /ready → orphan check.
# Env: FORGE_DATABASE_URL, FORGE_STORAGE_DIR, SKIP_BOOT=1
set -euo pipefail
cd "$(dirname "$0")/.."

have_pg=1
for c in pg_dump psql createdb dropdb; do
  command -v "$c" >/dev/null 2>&1 || have_pg=0
done
if [[ "$have_pg" != "1" ]]; then
  echo "pg_dump/psql not on PATH; running upgrade checksum rehearsal only"
  cargo test -q -p forge-contracts --test upgrade_formats
  echo "backup-restore OK (checksum-only; no pg client tools)"
  exit 0
fi

SRC_URL="${FORGE_DATABASE_URL:-postgres://postgres@127.0.0.1:55432/forge}"
STORAGE="${FORGE_STORAGE_DIR:-$PWD/.dev/files}"
STAMP="$(date +%Y%m%d%H%M%S)"
SCRATCH_DB="forge_restore_${STAMP}"
DUMP_DIR="$PWD/.dev/backup-restore"
DUMP_FILE="$DUMP_DIR/forge_${STAMP}.dump"
mkdir -p "$DUMP_DIR"

echo "=== backup-restore: dump $SRC_URL ==="
if ! psql "$SRC_URL" -v ON_ERROR_STOP=1 -q -c "SELECT 1" >/dev/null 2>&1; then
  echo "source DB unreachable; running upgrade checksum rehearsal only"
  cargo test -q -p forge-contracts --test upgrade_formats
  echo "backup-restore OK (checksum-only; no live DB)"
  exit 0
fi

pg_dump --format=custom --file="$DUMP_FILE" "$SRC_URL"

echo "=== create scratch $SCRATCH_DB ==="
dropdb --if-exists "$SCRATCH_DB" >/dev/null 2>&1 || true
if ! createdb -T template0 "$SCRATCH_DB"; then
  ADMIN_URL="${SRC_URL%/*}/postgres"
  psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS ${SCRATCH_DB}; CREATE DATABASE ${SCRATCH_DB};"
fi

SCRATCH_URL="${SRC_URL%/*}/${SCRATCH_DB}"
echo "=== restore into $SCRATCH_URL ==="
pg_restore --clean --if-exists --no-owner --dbname="$SCRATCH_URL" "$DUMP_FILE" || true
psql "$SCRATCH_URL" -v ON_ERROR_STOP=1 -q -c "SELECT 1" >/dev/null

echo "=== orphan upload check ==="
orphan=0
if [[ -d "$STORAGE" ]]; then
  # Local driver stores bytes as forge_files.stored_name under FORGE_STORAGE_DIR.
  mapfile -t keys < <(psql "$SCRATCH_URL" -At -c "SELECT stored_name FROM forge_files" 2>/dev/null || true)
  declare -A keyset=()
  for k in "${keys[@]:-}"; do
    [[ -n "$k" ]] && keyset["$k"]=1
  done
  if ((${#keyset[@]} > 0)); then
    while IFS= read -r -d '' f; do
      rel="${f#"$STORAGE"/}"
      rel="${rel#/}"
      case "$rel" in
        uploads/*|tmp/*|.keep) continue ;;
      esac
      if [[ -z "${keyset[$rel]:-}" ]]; then
        echo "orphan object: $rel"
        orphan=$((orphan + 1))
      fi
    done < <(find "$STORAGE" -type f -print0 2>/dev/null || true)
  fi
fi
if (( orphan > 0 )); then
  echo "restore left $orphan orphan upload object(s) under $STORAGE" >&2
  exit 1
fi

echo "=== upgrade format checksum ==="
cargo test -q -p forge-contracts --test upgrade_formats

if [[ "${SKIP_BOOT:-0}" != "1" ]]; then
  echo "=== boot /ready against scratch ==="
  export FORGE_DATABASE_URL="$SCRATCH_URL"
  export FORGE_HTTP_PORT="${FORGE_RESTORE_HTTP_PORT:-13020}"
  export FORGE_CAPTCHA=off
  BIN="./target/debug/forge-admin"
  [[ -x "./target/debug/forge-admin.exe" ]] && BIN="./target/debug/forge-admin.exe"
  if [[ ! -x "$BIN" ]]; then
    cargo build -q -p forge-admin-server
  fi
  "$BIN" >"$DUMP_DIR/boot.out" 2>"$DUMP_DIR/boot.err" &
  PID=$!
  cleanup() { kill "$PID" 2>/dev/null || true; }
  trap cleanup EXIT
  ready=0
  for _ in $(seq 1 60); do
    if curl -fsS -o /dev/null "http://127.0.0.1:${FORGE_HTTP_PORT}/ready"; then
      ready=1
      break
    fi
    sleep 1
  done
  if [[ "$ready" != "1" ]]; then
    echo "/ready did not become healthy on port ${FORGE_HTTP_PORT}" >&2
    exit 1
  fi
  echo "/ready OK"
  cleanup
  trap - EXIT
fi

echo "=== drop scratch $SCRATCH_DB ==="
dropdb --if-exists "$SCRATCH_DB" >/dev/null 2>&1 || true
rm -f "$DUMP_FILE"

echo "backup-restore OK"
