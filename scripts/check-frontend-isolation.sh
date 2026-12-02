#!/usr/bin/env bash
# Shells build independently against shared Admin SDK packages under packages/.
# Cross-app imports and local admin-core/admin-vue duplicates are forbidden.
set -euo pipefail
cd "$(dirname "$0")/.."

violations=()

allowed_packages=(
  packages/admin-spec
  packages/admin-core
  packages/admin-react
  packages/admin-vue
)
if [ -d packages ]; then
  while IFS= read -r -d '' pkg; do
    ok=0
    for allowed in "${allowed_packages[@]}"; do
      if [ "$pkg" = "$allowed" ]; then
        ok=1
        break
      fi
    done
    if [ "$ok" -eq 0 ]; then
      violations+=("unexpected package path: $pkg (only Admin SDK packages are allowed)")
    fi
  done < <(find packages -mindepth 1 -maxdepth 1 -type d -print0 2>/dev/null || true)
fi

check_shell() {
  local app="$1"
  local stack="$2"
  local dir="apps/forge-admin/$app"
  [ -e "$dir/package.json" ] || violations+=("$app missing package.json")
  [ -e "$dir/src/shell/manifest.ts" ] || violations+=("$app missing src/shell/manifest.ts")
  if [ -e "$dir/src/admin-core" ]; then
    violations+=("$app still has local src/admin-core (must use @forge/admin-core)")
  fi
  if [ -e "$dir/src/admin-vue" ]; then
    violations+=("$app still has local src/admin-vue (must use @forge/admin-vue)")
  fi
  if ! grep -q '"@forge/admin-core"' "$dir/package.json" 2>/dev/null; then
    violations+=("$app package.json missing @forge/admin-core")
  fi
  if ! grep -q '"@forge/admin-spec"' "$dir/package.json" 2>/dev/null; then
    violations+=("$app package.json missing @forge/admin-spec")
  fi
  if [ "$stack" = "react" ]; then
    if ! grep -q '"@forge/admin-react"' "$dir/package.json" 2>/dev/null; then
      violations+=("$app package.json missing @forge/admin-react")
    fi
  else
    if ! grep -q '"@forge/admin-vue"' "$dir/package.json" 2>/dev/null; then
      violations+=("$app package.json missing @forge/admin-vue")
    fi
  fi
  if grep -RIn --include='*.ts' --include='*.tsx' --include='*.vue' \
    -e 'from ["'\''][^"'\'']*apps/forge-admin/web' -e 'from ["'\'']\.\./web-' "$dir/src" >/dev/null 2>&1; then
    violations+=("$app src appears to import another shell")
  fi
  if grep -RIn --include='*.ts' --include='*.tsx' --include='*.vue' \
    -e 'from ["'\'']@admin-core["'\'']' -e 'src/admin-core' -e 'src/admin-vue' "$dir/src" >/dev/null 2>&1; then
    violations+=("$app still references local @admin-core / src/admin-core / src/admin-vue")
  fi
}

check_shell web react
check_shell web-shadcn react
check_shell web-tailadmin react
check_shell web-vben vue
check_shell web-soybean vue

if ((${#violations[@]} > 0)); then
  echo "FRONTEND ISOLATION violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "FRONTEND ISOLATION OK."
