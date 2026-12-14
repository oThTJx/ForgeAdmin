#!/usr/bin/env bash
# Structural standards from docs/STANDARDS.md (Module / Bundle / Profile).
set -euo pipefail
cd "$(dirname "$0")/.."

violations=()
add() { violations+=("$1"); }

core_modules=(
  forge-module-system
  forge-module-system-api
  forge-module-task
  forge-module-storage
  forge-module-messaging
  forge-module-messaging-api
  forge-module-integrations
  forge-module-ai
  forge-module-ai-api
)
sample_modules=(forge-module-orders forge-module-crm forge-module-member)
profile_modules=(forge-module-health forge-module-worker)
ecosystem_modules=(
  forge-module-distribution
  forge-module-distribution-api
  forge-module-mall
  forge-module-cms
  forge-module-affiliate
  forge-module-case-analysis
)

for d in crates/modules/*/; do
  [ -d "$d" ] || continue
  name=$(basename "$d")
  case "$name" in
    forge-module-system|forge-module-system-api|forge-module-task|forge-module-storage|forge-module-messaging|forge-module-messaging-api|forge-module-integrations|forge-module-ai|forge-module-ai-api|forge-module-member|forge-module-orders|forge-module-crm|forge-module-health|forge-module-worker|forge-module-distribution|forge-module-distribution-api|forge-module-mall|forge-module-cms|forge-module-affiliate|forge-module-case-analysis) ;;
    *) add "crates/modules/$name — unexpected module crate" ;;
  esac
done

while IFS= read -r -d '' p; do
  add "superseded plugin path must not exist: ${p#./}"
done < <(find crates apps -type d -name 'forge-plugin-*' -print0 2>/dev/null || true)

tracked() { git ls-files -- "$1" | grep -q .; }

for p in \
  crates/plugins apps/forge-admin/plugins plugins \
  crates/capabilities crates/extensions apps/forge-admin/extensions \
  crates/testing/forge-extension-testkit proto/forge/extension
do
  tracked "$p" && add "forbidden tracked path exists: $p"
done

for p in \
  crates/modules/forge-module-system \
  crates/modules/forge-module-task \
  crates/modules/forge-module-storage \
  crates/modules/forge-module-messaging \
  crates/modules/forge-module-messaging-api \
  crates/modules/forge-module-integrations \
  crates/modules/forge-module-member \
  crates/modules/forge-module-orders \
  crates/modules/forge-module-crm \
  crates/modules/forge-module-health \
  crates/modules/forge-module-worker \
  crates/compose/forge-compose \
  bundles/base.bundle.toml \
  bundles/admin.bundle.toml \
  apps/forge-admin/profile.toml \
  apps/forge-admin/server/src/catalog.rs \
  apps/api-minimal/profile.toml \
  apps/worker/profile.toml \
  bundles/README.md \
  docs/STANDARDS.md \
  AGENTS.md
do
  tracked "$p" || add "missing required tracked path: $p"
done

root=$(cat Cargo.toml)
for needle in \
  crates/modules/forge-module-system \
  crates/modules/forge-module-task \
  crates/modules/forge-module-storage \
  crates/modules/forge-module-messaging \
  crates/modules/forge-module-messaging-api \
  crates/modules/forge-module-integrations \
  crates/modules/forge-module-member \
  crates/modules/forge-module-orders \
  crates/modules/forge-module-crm \
  crates/modules/forge-module-health \
  crates/modules/forge-module-worker \
  crates/compose/forge-compose \
  apps/forge-admin/server
do
  grep -Fq "$needle" Cargo.toml || add "Cargo.toml members/deps missing path mention: $needle"
done
# api-minimal / worker are profile directories only — never workspace members / Cargo needles.
for p in apps/api-minimal/profile.toml apps/worker/profile.toml; do
  tracked "$p" || add "missing tracked profile-only path: $p"
done
if grep -Eq 'apps/api-minimal"|apps/worker"' Cargo.toml; then
  add "Cargo.toml must not list apps/api-minimal or apps/worker as workspace members"
fi
for banned in \
  crates/capabilities/ \
  crates/extensions/ \
  apps/forge-admin/extensions/ \
  crates/plugins/ \
  forge-plugin- \
  forge-extension-
do
  grep -Fq "$banned" Cargo.toml && add "Cargo.toml still references banned path/name: $banned" || true
done

for cap in "${core_modules[@]}"; do
  toml="crates/modules/$cap/Cargo.toml"
  if [ -f "$toml" ] && grep -Eq 'forge-module-orders|forge-module-crm' "$toml"; then
    add "$cap must not depend on sample business modules"
  fi
done

registry="apps/forge-admin/web/src/runtime/registry.ts"
if ! tracked "$registry"; then
  add "missing tracked frontend registry: $registry"
else
  grep -q 'biz\.orders' "$registry" || add "$registry missing biz.orders (sample module contract)"
  grep -q 'biz\.crm\.customers' "$registry" || add "$registry missing biz.crm.customers (CRM module contract)"
fi
for p in \
  apps/forge-admin/web/src/spec \
  apps/forge-admin/web/src/admin \
  apps/forge-admin/web/src/spec/admin-schema.json
do
  tracked "$p" || add "missing tracked product frontend layer: $p"
done
tracked packages && add "tracked root packages/ must not exist (Admin frontend is inside apps/forge-admin/web)"
for legacy in \
  apps/forge-admin/web-shadcn \
  apps/forge-admin/web-vben \
  apps/forge-admin/web-soybean \
  apps/forge-admin/web-tailadmin \
  templates/minimal-api \
  templates/worker-service \
  templates/admin-app
do
  tracked "$legacy" && add "tracked legacy path must not exist: $legacy"
done

while IFS= read -r line; do
  [ -n "$line" ] && add "Extension worldview symbol: $line"
done < <(
  grep -RIn --include='*.rs' -E 'ExtensionHost|ExtensionManifest|forge_extension_|trait Extension\b' \
    crates/modules apps crates/compose crates/tools/forge-cli 2>/dev/null \
    | grep -v '/target/' || true
)

while IFS= read -r line; do
  [ -n "$line" ] && add "superseded Extension vocabulary: $line"
done < <(
  grep -RIn --include='*.ts' --include='*.tsx' \
    -E '插件化|写插件|compile-time plugins|plugin-first admin' \
    apps/forge-admin/web/src/pages apps/forge-admin/web/src/admin/shell/i18n 2>/dev/null || true
)

# No public host-assembly free functions on modules. Route helpers returning
# RouterContribution / PublicRouterContribution are allowed (the host mounts typed
# Axum trees after services exist), as are read-only catalog accessors returning
# static metadata with no state argument (`system_permission_codes`). Anything that
# takes host state and hands the host a router / service list still fails.
read_only_catalog_fns='system_permission_codes'
while IFS= read -r line; do
  [ -n "$line" ] && add "public assembly bypass: $line"
done < <(
  grep -RIn --include='*.rs' -E '^\s*pub fn (menu_seeds|permission_codes|audit_resources|default_menu_seeds|system_permission_codes)\b' \
    crates/modules 2>/dev/null \
    | grep -vE "pub fn (${read_only_catalog_fns})\b" || true
)

for name in "${core_modules[@]}" "${sample_modules[@]}" "${profile_modules[@]}" "${ecosystem_modules[@]}"; do
  toml="crates/modules/$name/Cargo.toml"
  if [ -f "$toml" ]; then
    pkg=$(grep -E '^\s*name\s*=' "$toml" | head -n1 | sed -E 's/.*"([^"]+)".*/\1/')
    [ "$pkg" = "$name" ] || add "crates/modules/$name/Cargo.toml package name must be \"$name\""
  fi
done

for p in \
  apps/forge-admin/server/src/wiring/mod.rs \
  apps/forge-admin/server/src/wiring/modules.rs \
  apps/forge-admin/server/src/host_services.rs \
  apps/forge-admin/server/src/module_builds.rs \
  crates/kernel/forge-kernel/src/module/graph.rs \
  crates/runtime/forge-jobs/src/contribution.rs
do
  tracked "$p" || add "missing tracked assembly path: $p"
done
grep -q 'fn require_feature' apps/forge-admin/server/src/catalog.rs \
  || add "apps/forge-admin/server/src/catalog.rs must define require_feature (profile/feature fail-closed)"
grep -q 'requires' crates/kernel/forge-kernel/src/module/graph.rs \
  && grep -q 'provides' crates/kernel/forge-kernel/src/module/graph.rs \
  && grep -q 'MissingSeam' crates/kernel/forge-kernel/src/module/graph.rs \
  || add "forge-kernel graph.rs must topo-sort by Seam requires/provides (MissingSeam)"
grep -q 'JobHandlerContribution' crates/runtime/forge-jobs/src/lib.rs \
  || add "forge-jobs must re-export JobHandlerContribution"
grep -q 'ResourceProviderContribution' crates/runtime/forge-admin-runtime/src/contribution.rs \
  || add "forge-admin-runtime must define ResourceProviderContribution"
if [ -f .cursor/rules/forge-standards.mdc ] && \
  grep -Eq 'forge-admin-system|forge-admin-task|forge-admin-storage|forge-admin-orders|forge-admin-crm' \
    .cursor/rules/forge-standards.mdc; then
  add ".cursor/rules/forge-standards.mdc still references forge-admin-* module crate names"
fi

while IFS= read -r line; do
  [ -n "$line" ] && add "CI references deleted extension crate: $line"
done < <(
  grep -RIn -E 'cargo[[:space:]]+(test|check|build|run).*forge-extension-' \
    .github 2>/dev/null || true
)

# AI authoring structural fixtures (Plan 3B) — prefer PowerShell harness
if [ -f scripts/ai-authoring/check-scenario.ps1 ]; then
  if command -v pwsh >/dev/null 2>&1; then
    pwsh -NoProfile -File scripts/ai-authoring/check-scenario.ps1 -Scenario AllFixtures \
      || add "ai-authoring AllFixtures failed"
    if pwsh -NoProfile -File scripts/ai-authoring/check-scenario.ps1 -Scenario incomplete; then
      add "ai-authoring incomplete scenario must fail (negative harness)"
    fi
  elif command -v powershell >/dev/null 2>&1; then
    powershell -NoProfile -File scripts/ai-authoring/check-scenario.ps1 -Scenario AllFixtures \
      || add "ai-authoring AllFixtures failed"
    if powershell -NoProfile -File scripts/ai-authoring/check-scenario.ps1 -Scenario incomplete; then
      add "ai-authoring incomplete scenario must fail (negative harness)"
    fi
  else
    add "ai-authoring harness requires pwsh/powershell"
  fi
else
  add "missing scripts/ai-authoring/check-scenario.ps1"
fi

# Optional browser e2e golden path (opt-in; needs running Admin stack)
if [ "${REQUIRE_E2E:-0}" = "1" ]; then
  echo "== REQUIRE_E2E=1: browser golden path =="
  if [ -f scripts/e2e-admin.sh ]; then
    bash scripts/e2e-admin.sh || add "REQUIRE_E2E browser golden path failed (e2e-admin.sh)"
  else
    add "REQUIRE_E2E=1 but scripts/e2e-admin.sh missing"
  fi
fi

# ADR-024 host thinness soft LOC budgets
wiring_budget=400
openapi_budget=800
if [ -d apps/forge-admin/server/src/wiring ]; then
  for f in apps/forge-admin/server/src/wiring/*.rs; do
    [ -f "$f" ] || continue
    lines=$(wc -l < "$f" | tr -d ' ')
    if [ "$lines" -gt "$wiring_budget" ]; then
      add "ADR-024 wiring soft budget: $f has $lines lines (prefer ≤ $wiring_budget); add allowlist + reason or slim"
    fi
  done
fi
if [ -d apps/forge-admin/server/src/openapi ]; then
  while IFS= read -r -d '' f; do
    lines=$(wc -l < "$f" | tr -d ' ')
    if [ "$lines" -gt "$openapi_budget" ]; then
      add "ADR-024 openapi soft budget: $f has $lines lines (prefer ≤ $openapi_budget); add allowlist + reason or slim"
    fi
  done < <(find apps/forge-admin/server/src/openapi -type f -name '*.rs' -print0)
fi

if [ "${#violations[@]}" -gt 0 ]; then
  echo "standards violations:"
  printf '  %s\n' "${violations[@]}"
  exit 1
fi
echo "standards OK"
