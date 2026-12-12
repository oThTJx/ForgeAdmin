#!/usr/bin/env bash
# Boot the golden path and assert the security-critical HTTP flows.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build -q -p golden-path

PORT="${FORGE_HTTP_PORT:-3010}"
BIN=./target/debug/golden-path
[ -f "$BIN.exe" ] && BIN="$BIN.exe"

FORGE_HTTP_PORT="$PORT" "$BIN" > /tmp/forge-golden-smoke.log 2>&1 &
PID=$!
trap 'kill "$PID" 2>/dev/null || true' EXIT

code=""
for _ in $(seq 1 60); do
  code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/health" || true)
  [ "$code" = "200" ] && break
  sleep 0.5
done
if [ "$code" != "200" ]; then
  echo "golden path did not become healthy (last=$code)"
  cat /tmp/forge-golden-smoke.log
  exit 1
fi

login() {
  curl -s -X POST "http://127.0.0.1:$PORT/auth/login" \
    -H 'content-type: application/json' \
    -H 'X-Forge-Return-Token: true' -d "$1"
}
token_of() {
  printf '%s' "$1" | sed -n 's/.*"token":"\([^"]*\)".*/\1/p'
}

ALICE=$(login '{"username":"alice","password":"alice","entry":"console-a"}')
AT=$(token_of "$ALICE")
if [ -z "$AT" ]; then
  echo "alice login failed: $ALICE"
  exit 1
fi

code=$(curl -s -o /tmp/forge-golden-notes.json -w '%{http_code}' \
  "http://127.0.0.1:$PORT/admin/notes" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ] || ! grep -q 'East note' /tmp/forge-golden-notes.json; then
  echo "alice list failed (status=$code)"
  cat /tmp/forge-golden-notes.json
  exit 1
fi

code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/admin/notes")
if [ "$code" != "401" ]; then
  echo "unauthenticated list expected 401, got $code"
  exit 1
fi

code=$(curl -s -o /dev/null -w '%{http_code}' \
  "http://127.0.0.1:$PORT/admin/audit" -H "Authorization: Bearer $AT")
if [ "$code" != "403" ]; then
  echo "audit without audit.read expected 403, got $code"
  exit 1
fi

code=$(curl -s -o /dev/null -w '%{http_code}' -X POST \
  "http://127.0.0.1:$PORT/auth/login" -H 'content-type: application/json' \
  -d '{"username":"alice","password":"alice","entry":"admin"}')
if [ "$code" != "403" ]; then
  echo "entry escalation expected 403, got $code"
  exit 1
fi

OPS=$(login '{"username":"ops","password":"ops","entry":"admin"}')
OT=$(token_of "$OPS")
code=$(curl -s -o /dev/null -w '%{http_code}' \
  "http://127.0.0.1:$PORT/admin/audit?limit=5" -H "Authorization: Bearer $OT")
if [ "$code" != "200" ]; then
  echo "ops audit expected 200, got $code"
  exit 1
fi

echo "golden path smoke OK"