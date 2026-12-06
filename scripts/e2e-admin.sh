#!/usr/bin/env bash
# Visual + interaction smoke for the product web. Requires dev-admin-stack.sh (API + SPA).
# UI_EDGE / UI_CHROME: browser path. SMOKE=1 (default) screenshots;
# CRUD=1 also mutates test rows; GOLDEN=1 runs Task 32 golden path
# (login → dashboard → CRUD → upload → jobs → campaign → audit).
set -euo pipefail
cd "$(dirname "$0")/.."

if ! curl -fsS -o /dev/null "http://127.0.0.1:3020/health"; then
  echo "API :3020 is not responding; run scripts/dev-admin-stack.sh first" >&2
  exit 1
fi
if ! curl -fsS -o /dev/null "http://127.0.0.1:5180/"; then
  echo "frontend :5180 is not responding; run scripts/dev-admin-stack.sh first" >&2
  exit 1
fi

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

echo "== web visual smoke =="
(cd apps/forge-admin/web && node scripts/ui-check.mjs)
if [ "${CRUD:-0}" = "1" ]; then
  reset_crud_data
  echo "== web CRUD smoke =="
  (cd apps/forge-admin/web && node scripts/ui-crud-check.mjs)
fi
if [ "${GOLDEN:-0}" = "1" ] || [ "${CRUD:-0}" = "1" ]; then
  echo "== web golden path (Task 32) =="
  (cd apps/forge-admin/web && node scripts/ui-golden-path.mjs)
fi
echo "e2e-admin OK"
