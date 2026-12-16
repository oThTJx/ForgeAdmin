#!/usr/bin/env bash
# Canonical architecture invariant gate (Plan 06 Task 9).
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
violate() { echo " - $*" >&2; fail=1; }

for p in crates/plugins apps/forge-admin/plugins plugins; do
  if [[ -d "$p" ]]; then
    violate "forbidden path exists: $p"
  fi
done

shopt -s nullglob
for shell in apps/forge-admin/web*; do
  [[ -d "$shell" ]] || continue
  for dup in src/admin-core src/admin-vue; do
    if [[ -e "$shell/$dup" ]]; then
      violate "local Admin SDK duplicate: $shell/$dup"
    fi
  done
done

for cap in forge-module-system forge-module-task forge-module-storage forge-module-crm; do
  mapfile -t hits < <(find crates/modules -type d -name "$cap" 2>/dev/null)
  if [[ ${#hits[@]} -ne 1 ]]; then
    violate "expected exactly one crates/modules/**/$cap, found ${#hits[@]}"
    continue
  fi
  toml="${hits[0]}/Cargo.toml"
  if [[ ! -f "$toml" ]]; then
    violate "missing Cargo.toml for $cap"
    continue
  fi
  if grep -Eq 'forge-extension-(api|host|remote)' "$toml"; then
    violate "$cap must not depend on deleted extension infrastructure"
  fi
done

for p in crates/capabilities crates/extensions apps/forge-admin/extensions crates/testing/forge-extension-testkit; do
  if [[ -e "$p" ]]; then
    violate "forbidden legacy path exists: $p"
  fi
done

banned=(
  AdminContributionBag
  AdminPluginBag
  PluginManifest
  PluginModule
  PluginCapability
  PluginPreflight
  PluginBuilder
  SystemPlugin
  TaskPlugin
  StoragePlugin
  forge.plugin.
  MemoryPluginMigrationLedger
  PgPluginMigrationStore
  forge_plugin_migrations
  forge_migrations
  validate_plugin
  ResourceDefinition::new
)

while IFS= read -r -d '' file; do
  base="$(basename "$file")"
  case "$base" in
    check-canonical-architecture.sh|check-canonical-architecture.ps1|migration.rs|migrations.rs) continue ;;
  esac
  case "$file" in
    *pg_migration*|*migrate*) continue ;;
  esac
  for pattern in "${banned[@]}"; do
    if grep -Fq "$pattern" "$file"; then
      violate "banned symbol \`$pattern\` in $file"
    fi
  done
done < <(find apps crates \
  \( -path '*/target/*' -o -path '*/node_modules/*' -o -path '*/dist/*' \
     -o -path '*/migrations/*' -o -path '*/fixtures/*' -o -path '*/archive/*' \) -prune -o \
  -type f \( -name '*.rs' -o -name '*.ts' -o -name '*.tsx' -o -name '*.vue' \
             -o -name '*.js' -o -name '*.mjs' -o -name '*.toml' \) -print0 \
  2>/dev/null)

if [[ "$fail" -ne 0 ]]; then
  echo "check-canonical-architecture failed" >&2
  exit 1
fi
echo "check-canonical-architecture OK"
