#!/usr/bin/env bash
# Each frontend is a standalone deliverable: no cross-app imports, no shared workspace package.
set -euo pipefail
cd "$(dirname "$0")/.."

violations=()

if [ -e packages ]; then
  violations+=("packages/ must not exist; copy shared frontend code into each app")
fi

for app in web web-shadcn web-tailadmin web-vben web-soybean; do
  dir="apps/forge-admin/$app"
  [ -e "$dir/src/admin-core/index.ts" ] || violations+=("$app missing src/admin-core/index.ts")
  [ -e "$dir/package.json" ] || violations+=("$app missing package.json")

  if [ -f "$dir/package.json" ] && grep -q 'workspace:' "$dir/package.json"; then
    violations+=("$app package.json still uses workspace: dependencies")
  fi

  if grep -RIn --include='*.ts' --include='*.tsx' --include='*.vue' -e '@forge/admin-core' -e '@forge/admin-vue' -e 'packages/' "$dir/src" >/dev/null 2>&1; then
    violations+=("$app src still references shared packages/@forge imports")
  fi
done

for app in web-vben web-soybean; do
  [ -e "apps/forge-admin/$app/src/admin-vue/index.ts" ] || violations+=("$app missing src/admin-vue/index.ts")
done

if ((${#violations[@]} > 0)); then
  echo "FRONTEND ISOLATION violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "FRONTEND ISOLATION OK."
