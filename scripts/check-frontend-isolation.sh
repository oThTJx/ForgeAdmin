#!/usr/bin/env bash
# Single-product frontend layout gate for apps/forge-admin/web.
set -euo pipefail
cd "$(dirname "$0")/.."

violations=()
tracked() { git ls-files -- "$1" | grep -q .; }

if [ -d packages ] && tracked packages; then
  violations+=("tracked root packages/ must not exist; Admin frontend lives under apps/forge-admin/web")
fi

for legacy in web-shadcn web-vben web-soybean web-tailadmin; do
  if [ -e "apps/forge-admin/$legacy" ] && tracked "apps/forge-admin/$legacy"; then
    violations+=("tracked legacy multi-shell path must not exist: apps/forge-admin/$legacy")
  fi
done

dir="apps/forge-admin/web"
[ -e "$dir/package.json" ] || violations+=("web missing package.json")
[ -e "$dir/src/shell/manifest.ts" ] || violations+=("web missing src/shell/manifest.ts")
[ -e "$dir/src/spec/index.ts" ] || violations+=("web missing src/spec (admin contract layer)")
[ -e "$dir/src/admin/index.ts" ] || violations+=("web missing src/admin (admin runtime layer)")

if [ -e "$dir/src/admin-core" ]; then
  violations+=("web still has legacy src/admin-core")
fi
if [ -e "$dir/src/admin-vue" ]; then
  violations+=("web still has legacy src/admin-vue")
fi

if grep -qE '"@forge/admin-(spec|core|react|vue)"' "$dir/package.json" 2>/dev/null; then
  violations+=("web package.json must not depend on @forge/admin-* workspace packages")
fi

if grep -RIn --include='*.ts' --include='*.tsx' --include='*.vue' \
  -e 'from ["'\'']@forge/admin-' "$dir/src" >/dev/null 2>&1; then
  violations+=("web src still imports @forge/admin-* workspace packages")
fi

if grep -RIn --include='*.ts' --include='*.tsx' --include='*.vue' \
  -e 'from ["'\'']@admin-core["'\'']' -e 'src/admin-core' -e 'src/admin-vue' "$dir/src" >/dev/null 2>&1; then
  violations+=("web still references legacy @admin-core / src/admin-core / src/admin-vue")
fi

if ((${#violations[@]} > 0)); then
  echo "FRONTEND ISOLATION violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "FRONTEND ISOLATION OK."
