#!/usr/bin/env bash
# Local dev stack: disposable Postgres (port 55432) + forge-admin API (3020) + five SPA dev servers.
# Requirements: Rust toolchain, Node 22+, pnpm 11, PostgreSQL 18 binaries, Chrome/Edge for e2e.
# Windows default PG_BIN; override on other hosts, e.g. PG_BIN=/usr/lib/postgresql/16/bin.
set -euo pipefail
cd "$(dirname "$0")/.."

PG_BIN="${PG_BIN:-/d/software/PostgreSQL/bin}"
export PATH="$PG_BIN:$PATH"
export FORGE_DATABASE_URL="${FORGE_DATABASE_URL:-postgres://postgres@127.0.0.1:55432/forge}"
export FORGE_ADMIN_PASSWORD="${FORGE_ADMIN_PASSWORD:-Admin12345}"
export FORGE_CAPTCHA="${FORGE_CAPTCHA:-off}"
export FORGE_HTTP_PORT="${FORGE_HTTP_PORT:-3020}"
export FORGE_STORAGE_DIR="${FORGE_STORAGE_DIR:-$PWD/.dev/files}"
export RUST_LOG="${RUST_LOG:-warn}"

mkdir -p .dev
if [ ! -f .dev/pgdata/PG_VERSION ]; then
  echo "== init disposable Postgres =="
  initdb -D .dev/pgdata -U postgres -A trust --encoding=UTF8 --no-locale >/dev/null
fi
if ! pg_isready -h 127.0.0.1 -p 55432 >/dev/null 2>&1; then
  echo "== start Postgres :55432 =="
  pg_ctl -D .dev/pgdata -o "-p 55432 -c listen_addresses=127.0.0.1" -l .dev/pg.log -w -t 60 start >/dev/null
fi
createdb -h 127.0.0.1 -p 55432 -U postgres forge 2>/dev/null || true

echo "== build API =="
cargo build -p forge-admin-server >/dev/null
API_BIN="./target/debug/forge-admin"
[ -x "./target/debug/forge-admin.exe" ] && API_BIN="./target/debug/forge-admin.exe"

echo "== start API :3020 =="
"$API_BIN" &
API_PID=$!

cleanup() {
  kill "$API_PID" 2>/dev/null || true
  jobs -p | xargs -r kill 2>/dev/null || true
}
trap cleanup EXIT INT TERM

echo "== start SPAs :5180-5184 =="
for app in web web-shadcn web-vben web-soybean web-tailadmin; do
  (cd "apps/forge-admin/$app" && pnpm dev) &
done

cat <<'URLS'

  Ant Design Pro  http://127.0.0.1:5180
  shadcn-admin   http://127.0.0.1:5181
  vue-vben-admin http://127.0.0.1:5182
  soybean-admin  http://127.0.0.1:5183
  TailAdmin      http://127.0.0.1:5184
  API            http://127.0.0.1:3020

  Login: admin / $FORGE_ADMIN_PASSWORD   (captcha off by default in this script)

URLS

wait
