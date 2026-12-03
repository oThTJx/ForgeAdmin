#!/usr/bin/env bash
# Structural standards from docs/STANDARDS.md
set -euo pipefail
cd "$(dirname "$0")/.."

violations=()
add() { violations+=("$1"); }

core_caps=" forge-admin-system forge-admin-task forge-admin-storage "

for d in crates/capabilities/*/; do
  [ -d "$d" ] || continue
  name="$(basename "$d")"
  case "$core_caps" in
    *" $name "*) ;;
    *) add "crates/capabilities/$name — only system/task/storage allowed under crates/capabilities" ;;
  esac
done

while IFS= read -r -d '' p; do
  add "superseded plugin path must not exist: ${p#./}"
done < <(find crates apps -type d -name 'forge-plugin-*' -print0 2>/dev/null || true)

for p in crates/plugins apps/forge-admin/plugins plugins; do
  [ -e "$p" ] && add "forbidden path exists: $p (use crates/capabilities, crates/extensions, apps/<host>/extensions)"
done

for p in \
  crates/capabilities/forge-admin-system \
  crates/capabilities/forge-admin-task \
  crates/capabilities/forge-admin-storage \
  crates/extensions/forge-extension-api \
  crates/extensions/forge-extension-host \
  apps/forge-admin/extensions/forge-admin-orders \
  apps/forge-admin/extensions/forge-admin-crm \
  docs/STANDARDS.md \
  AGENTS.md
do
  [ -e "$p" ] || add "missing required path: $p"
done

root="$(cat Cargo.toml)"
for needle in \
  crates/capabilities/forge-admin-system \
  crates/capabilities/forge-admin-task \
  crates/capabilities/forge-admin-storage \
  crates/extensions/forge-extension-api \
  crates/extensions/forge-extension-host \
  apps/forge-admin/extensions/forge-admin-orders \
  apps/forge-admin/extensions/forge-admin-crm
do
  echo "$root" | grep -Fq "$needle" || add "Cargo.toml members/deps missing path mention: $needle"
done
echo "$root" | grep -Eq 'crates/plugins/|apps/forge-admin/plugins/|forge-plugin-' && \
  add "Cargo.toml still references superseded plugins paths or package names" || true

for cap in forge-admin-system forge-admin-task forge-admin-storage; do
  toml="crates/capabilities/$cap/Cargo.toml"
  if [ -f "$toml" ] && grep -Eq 'forge-extension-api|forge-extension-host' "$toml"; then
    add "$cap must not depend on extension infrastructure"
  fi
done

registry="apps/forge-admin/web/src/registry.tsx"
if [ ! -e "$registry" ]; then
  add "missing frontend registry: $registry"
else
  grep -q 'biz\.orders' "$registry" || add "$registry missing biz.orders (sample extension contract)"
  grep -q 'biz\.crm\.customers' "$registry" || add "$registry missing biz.crm.customers (CRM extension contract)"
fi
for p in \
  apps/forge-admin/web/src/spec \
  apps/forge-admin/web/src/admin \
  apps/forge-admin/web/src/spec/admin-schema.json
do
  [ -e "$p" ] || add "missing product frontend layer: $p"
done
[ -d packages ] && add "root packages/ must not exist (Admin frontend is inside apps/forge-admin/web)" || true
for legacy in \
  apps/forge-admin/web-shadcn \
  apps/forge-admin/web-vben \
  apps/forge-admin/web-soybean \
  apps/forge-admin/web-tailadmin
do
  [ -e "$legacy" ] && add "legacy multi-shell path must not exist: $legacy" || true
done

if ((${#violations[@]} > 0)); then
  echo "STANDARDS violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "STANDARDS structural checks OK."
