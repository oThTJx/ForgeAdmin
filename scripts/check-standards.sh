#!/usr/bin/env bash
# Structural standards from docs/STANDARDS.md
set -euo pipefail
cd "$(dirname "$0")/.."

violations=()
add() { violations+=("$1"); }

for d in crates/plugins/*/; do
  [ -d "$d" ] || continue
  name="$(basename "$d")"
  if [ "$name" != "forge-plugin-api" ]; then
    add "crates/plugins/$name — only forge-plugin-api allowed under crates/plugins"
  fi
done

while IFS= read -r -d '' p; do
  rel="${p#./}"
  case "$rel" in
    crates/plugins/forge-plugin-api|crates/plugins/forge-plugin-api/*) ;;
    *) add "unexpected plugin crate path: $rel" ;;
  esac
done < <(find crates -type d -name 'forge-plugin-*' -print0 2>/dev/null || true)

for p in \
  crates/plugins/forge-plugin-api \
  apps/forge-admin/plugins/forge-plugin-system \
  apps/forge-admin/plugins/forge-plugin-task \
  apps/forge-admin/plugins/forge-plugin-storage \
  plugins/forge-plugin-orders \
  plugins/forge-plugin-crm \
  docs/STANDARDS.md \
  AGENTS.md
do
  [ -e "$p" ] || add "missing required path: $p"
done

root="$(cat Cargo.toml)"
for needle in \
  apps/forge-admin/plugins/forge-plugin-system \
  plugins/forge-plugin-orders \
  plugins/forge-plugin-crm \
  crates/plugins/forge-plugin-api
do
  echo "$root" | grep -Fq "$needle" || add "Cargo.toml members/deps missing path mention: $needle"
done
echo "$root" | grep -Eq 'crates/plugins/forge-plugin-(orders|system|crm)' && \
  add "Cargo.toml still points business/builtin plugins under crates/plugins" || true

grep -q 'biz\.orders' apps/forge-admin/web/src/plugins/registry.tsx || \
  add "web registry missing biz.orders keys (sample plugin contract)"
grep -q 'biz\.crm\.customers' apps/forge-admin/web/src/plugins/registry.tsx || \
  add "web registry missing biz.crm.customers keys (CRM plugin contract)"

if ((${#violations[@]} > 0)); then
  echo "STANDARDS violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "STANDARDS structural checks OK."
