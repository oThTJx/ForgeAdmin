#!/usr/bin/env bash
# Visual + interaction smoke for every frontend. Requires dev-admin-stack.sh (API + SPAs).
# UI_EDGE: path to Chrome/Edge. SMOKE=1 (default) screenshots; CRUD=1 also mutates test rows.
set -euo pipefail
cd "$(dirname "$0")/.."

if ! curl -fsS -o /dev/null "http://127.0.0.1:3020/health"; then
  echo "API :3020 is not responding; run scripts/dev-admin-stack.sh first" >&2
  exit 1
fi
for port in 5180 5181 5182 5183 5184; do
  if ! curl -fsS -o /dev/null "http://127.0.0.1:$port/"; then
    echo "frontend :$port is not responding; run scripts/dev-admin-stack.sh first" >&2
    exit 1
  fi
done

reset_crud_data() {
  local db_url="${FORGE_DATABASE_URL:-postgres://postgres@127.0.0.1:55432/forge}"
  local psql_bin="${PSQL_BIN:-psql}"
  command -v "$psql_bin" >/dev/null 2>&1 || return 0
  "$psql_bin" "$db_url" -v ON_ERROR_STOP=1 -q -c "
    UPDATE orders SET deleted=false WHERE id='o1';
    UPDATE forge_roles SET menu_ids='[]'::jsonb WHERE id='role-admin';
    DELETE FROM forge_user_extras WHERE user_id IN (SELECT id FROM forge_users WHERE username LIKE 'uitest%');
    DELETE FROM forge_users WHERE username LIKE 'uitest%';
  " >/dev/null
}

for app in web web-shadcn web-vben web-soybean web-tailadmin; do
  echo "== $app visual smoke =="
  (cd "apps/forge-admin/$app" && node scripts/ui-check.mjs)
  if [ "${CRUD:-0}" = "1" ]; then
    reset_crud_data
    echo "== $app CRUD smoke =="
    (cd "apps/forge-admin/$app" && node scripts/ui-crud-check.mjs)
  fi
done
