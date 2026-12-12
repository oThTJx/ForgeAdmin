#!/usr/bin/env bash
# Boot the Forge Admin product host and assert the core admin flows.
# Mirrors scripts/smoke-forge-admin.ps1 for CI (bash).
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build -q -p forge-admin-server
: "${FORGE_ADMIN_PASSWORD:?Set FORGE_ADMIN_PASSWORD to the seeded admin password}"
command -v jq >/dev/null || { echo "jq is required" >&2; exit 1; }

# Product requires Postgres. Default to the docker-compose database if unset.
export FORGE_DATABASE_URL="${FORGE_DATABASE_URL:-postgres://postgres:postgres@127.0.0.1:5432/forge}"
PORT="${FORGE_HTTP_PORT:-3020}"
BASE="http://127.0.0.1:$PORT"
BIN=./target/debug/forge-admin
[ -f "$BIN.exe" ] && BIN="$BIN.exe"

FORGE_HTTP_PORT="$PORT" "$BIN" > /tmp/forge-admin-smoke.log 2>&1 &
PID=$!
trap 'kill "$PID" 2>/dev/null || true' EXIT

code=""
for _ in $(seq 1 60); do
  code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/health" || true)
  [ "$code" = "200" ] && break
  sleep 0.5
done
if [ "$code" != "200" ]; then
  echo "forge-admin did not become healthy (last=$code)"
  cat /tmp/forge-admin-smoke.log
  exit 1
fi

code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/ready")
if [ "$code" != "200" ]; then
  echo "readiness /ready expected 200, got $code"
  exit 1
fi

code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/docs")
if [ "$code" != "200" ]; then
  echo "swagger /docs expected 200, got $code"
  exit 1
fi

login() {
  curl -s -X POST "http://127.0.0.1:$PORT/auth/login" \
    -H 'content-type: application/json' \
    -H 'X-Forge-Return-Token: true' \
    -d '{"username":"admin","password":"admin123","entry":"admin"}'
}
token_of() {
  printf '%s' "$1" | sed -n 's/.*"token":"\([^"]*\)".*/\1/p'
}

AL=$(login)
AT=$(token_of "$AL")
if [ -z "$AT" ]; then
  echo "admin login failed: $AL"
  exit 1
fi

# i18n: switch to en-US, verify /me + menu title_i18n; restored at the end.
code=$(curl -s -o /dev/null -w '%{http_code}' -X POST "$BASE/auth/locale" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d '{"locale":"en-US"}')
if [ "$code" != "200" ]; then
  echo "set locale expected 200, got $code"
  exit 1
fi
curl -s "$BASE/auth/me" -H "Authorization: Bearer $AT" | grep -q '"locale":"en-US"' \
  || { echo "me.locale is not en-US"; exit 1; }
curl -s "$BASE/admin/menus/tree" -H "Authorization: Bearer $AT" | grep -q '"title_i18n"' \
  || { echo "menu title_i18n missing"; exit 1; }

get() {
  curl -s -o /tmp/forge-admin-resp.json -w '%{http_code}' \
    "http://127.0.0.1:$PORT$1" -H "Authorization: Bearer $AT"
}

check() {
  local path="$1" expect="$2" code
  code=$(get "$path")
  if [ "$code" != "$expect" ]; then
    echo "GET $path expected $expect got $code"
    cat /tmp/forge-admin-resp.json
    exit 1
  fi
}

check "/admin/menus/tree" 200
check "/admin/dashboard" 200
check "/admin/users" 200
check "/admin/roles" 200
check "/admin/orders?pagination[page]=1&pagination[pageSize]=10" 200
check "/admin/jobs" 200

code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/admin/users")
if [ "$code" != "401" ]; then
  echo "unauthenticated /admin/users expected 401, got $code"
  exit 1
fi

# Users: create -> limited login (403) -> search -> reset -> delete.
UNAME="smoke_$(date +%s)_$$"
NEWU=$(curl -s -X POST "$BASE/admin/users" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d "{\"username\":\"$UNAME\",\"password\":\"Smoke1234\",\"status\":\"active\",\"role_ids\":[],\"allowed_entries\":[\"admin\"]}")
UID_=$(printf '%s' "$NEWU" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
if [ -z "$UID_" ]; then
  echo "create user failed: $NEWU"
  exit 1
fi
LIM=$(curl -s -X POST "$BASE/auth/login" -H 'content-type: application/json' \
  -H 'X-Forge-Return-Token: true' \
  -d "{\"username\":\"$UNAME\",\"password\":\"Smoke1234\",\"entry\":\"admin\"}")
LT=$(token_of "$LIM")
if [ -z "$LT" ]; then
  echo "limited user login failed: $LIM"
  exit 1
fi
for path in /admin/users /admin/orders; do
  code=$(curl -s -o /dev/null -w '%{http_code}' "$BASE$path" -H "Authorization: Bearer $LT")
  if [ "$code" != "403" ]; then
    echo "limited user GET $path expected 403, got $code"
    exit 1
  fi
done
code=$(curl -s -o /tmp/fa-users.json -w '%{http_code}' \
  "$BASE/admin/users?q=$UNAME&pagination[page]=1&pagination[pageSize]=1" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ] || ! grep -q "$UNAME" /tmp/fa-users.json; then
  echo "user search failed (status=$code)"; cat /tmp/fa-users.json; exit 1
fi
curl -s -o /dev/null -X PUT "$BASE/admin/users/$UID_" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d "{\"username\":\"$UNAME\",\"status\":\"active\",\"role_ids\":[]}"
curl -s -o /dev/null -X POST "$BASE/admin/users/$UID_/reset-password" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d '{"password":"Smoke5678"}'
code=$(curl -s -o /dev/null -w '%{http_code}' -X DELETE \
  "$BASE/admin/users/$UID_" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ]; then
  echo "delete user expected 200, got $code"
  exit 1
fi

# Orders: create -> patch -> LIKE search -> delete.
NEWO=$(curl -s -X POST "$BASE/admin/orders" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d '{"data":{"title":"Smoke Order","qty":2,"owner_id":"admin","site":"hq"}}')
OID=$(printf '%s' "$NEWO" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
if [ -z "$OID" ]; then
  echo "create order failed: $NEWO"
  exit 1
fi
curl -s -o /dev/null -X PATCH "$BASE/admin/orders/$OID" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d '{"data":{"title":"Smoke Updated"}}'
code=$(curl -s -o /tmp/fa-orders.json -w '%{http_code}' \
  "$BASE/admin/orders?title_contains=Updated" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ] || ! grep -q "$OID" /tmp/fa-orders.json; then
  echo "orders LIKE search failed (status=$code)"; cat /tmp/fa-orders.json; exit 1
fi
code=$(curl -s -o /dev/null -w '%{http_code}' -X DELETE \
  "$BASE/admin/orders/$OID" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ]; then
  echo "delete order expected 200, got $code"
  exit 1
fi

# Jobs: enqueue a registered job.
code=$(curl -s -o /tmp/fa-enq.json -w '%{http_code}' -X POST "$BASE/admin/jobs" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d '{"name":"demo.echo","payload":{"smoke":true}}')
if [ "$code" != "200" ]; then
  echo "enqueue job expected 200, got $code"; cat /tmp/fa-enq.json; exit 1
fi

# File storage: upload -> download -> delete.
B64=$(printf 'hello' | base64)
UP=$(curl -s -X POST "http://127.0.0.1:$PORT/admin/files" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d "{\"filename\":\"smoke.txt\",\"content_base64\":\"$B64\"}")
FID=$(printf '%s' "$UP" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
if [ -z "$FID" ]; then
  echo "file upload failed: $UP"
  exit 1
fi
code=$(curl -s -o /dev/null -w '%{http_code}' \
  "http://127.0.0.1:$PORT/admin/files/$FID/download" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ]; then
  echo "file download expected 200, got $code"
  exit 1
fi
code=$(curl -s -o /dev/null -w '%{http_code}' -X DELETE \
  "http://127.0.0.1:$PORT/admin/files/$FID" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ]; then
  echo "file delete expected 200, got $code"
  exit 1
fi

# Scheduled jobs: create -> list -> delete (DB-backed).
SC=$(curl -s -X POST "http://127.0.0.1:$PORT/admin/job-schedules" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d '{"job":"demo.echo","cron":"*/5 * * * *","payload":{},"enabled":true}')
SID=$(printf '%s' "$SC" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
if [ -z "$SID" ]; then
  echo "schedule create failed: $SC"
  exit 1
fi
check "/admin/job-schedules" 200
code=$(curl -s -o /dev/null -w '%{http_code}' -X DELETE \
  "http://127.0.0.1:$PORT/admin/job-schedules/$SID" -H "Authorization: Bearer $AT")
if [ "$code" != "200" ]; then
  echo "schedule delete expected 200, got $code"
  exit 1
fi

# Restore admin locale so repeated runs start from zh-CN.
curl -s -o /dev/null -X POST "$BASE/auth/locale" \
  -H "Authorization: Bearer $AT" -H 'content-type: application/json' \
  -d '{"locale":"zh-CN"}'

echo "forge-admin smoke OK"
