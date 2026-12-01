#!/usr/bin/env bash
# Structural standards from docs/STANDARDS.md
set -euo pipefail
cd "$(dirname "$0")/.."

violations=()
add() { violations+=("$1"); }

core_plugins=" forge-plugin-api forge-plugin-system forge-plugin-task forge-plugin-storage "

for d in crates/plugins/*/; do
  [ -d "$d" ] || continue
  name="$(basename "$d")"
  case "$core_plugins" in
    *" $name "*) ;;
    *) add "crates/plugins/$name — only api/system/task/storage allowed under crates/plugins" ;;
  esac
done

while IFS= read -r -d '' p; do
  name="$(basename "$p")"
  case "$core_plugins" in
    *" $name "*) ;;
    *) add "unexpected plugin crate path: ${p#./}" ;;
  esac
done < <(find crates -type d -name 'forge-plugin-*' -print0 2>/dev/null || true)

for p in \
  crates/plugins/forge-plugin-api \
  crates/plugins/forge-plugin-system \
  crates/plugins/forge-plugin-task \
  crates/plugins/forge-plugin-storage \
  apps/forge-admin/plugins/forge-plugin-orders \
  apps/forge-admin/plugins/forge-plugin-crm \
  docs/STANDARDS.md \
  AGENTS.md
do
  [ -e "$p" ] || add "missing required path: $p"
done

if [ -e plugins ]; then
  add "root plugins/ is forbidden; core plugins live in crates/plugins, business plugins in apps/<host>/plugins"
fi

root="$(cat Cargo.toml)"
for needle in \
  crates/plugins/forge-plugin-api \
  crates/plugins/forge-plugin-system \
  crates/plugins/forge-plugin-task \
  crates/plugins/forge-plugin-storage \
  apps/forge-admin/plugins/forge-plugin-orders \
  apps/forge-admin/plugins/forge-plugin-crm
do
  echo "$root" | grep -Fq "$needle" || add "Cargo.toml members/deps missing path mention: $needle"
done
echo "$root" | grep -Eq 'apps/forge-admin/plugins/forge-plugin-(system|task|storage)' && \
  add "Cargo.toml still points core plugins under apps/forge-admin/plugins" || true

for registry in \
  apps/forge-admin/web/src/plugins/registry.tsx \
  apps/forge-admin/web-shadcn/src/registry.tsx \
  apps/forge-admin/web-vben/src/registry.ts \
  apps/forge-admin/web-soybean/src/registry.ts \
  apps/forge-admin/web-tailadmin/src/registry.tsx
do
  if [ ! -e "$registry" ]; then
    add "missing frontend registry: $registry"
    continue
  fi
  grep -q 'biz\.orders' "$registry" || add "$registry missing biz.orders (sample plugin contract)"
  grep -q 'biz\.crm\.customers' "$registry" || add "$registry missing biz.crm.customers (CRM plugin contract)"
done

if ((${#violations[@]} > 0)); then
  echo "STANDARDS violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "STANDARDS structural checks OK."
