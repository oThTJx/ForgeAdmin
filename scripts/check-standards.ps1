# Structural standards from docs/STANDARDS.md (Module / Bundle / Profile).
# Usage: pwsh scripts/check-standards.ps1
#        pwsh scripts/check-standards.ps1 -Fixture host-loc-oversize
param(
    [string]$Fixture = ""
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

if ($Fixture -eq "host-loc-oversize") {
    $fixture = "scripts/check-host-loc.fixtures/oversize-wiring.rs"
    if (-not (Test-Path $fixture)) {
        Write-Host "missing $fixture" -ForegroundColor Red
        exit 1
    }
    $lines = @(Get-Content $fixture).Count
    if ($lines -le 400) {
        Write-Host "fixture too small ($lines lines); expected > 400" -ForegroundColor Red
        exit 1
    }
    Write-Host "fixture host-loc-oversize detected $lines lines (soft budget would fail)"
    exit 0
}

$violations = @()
function Add-Violation([string]$msg) {
    $script:violations += $msg
}
function Has-TrackedContent([string]$path) {
    return @(git ls-files -- $path).Count -gt 0
}

$coreModules = @(
    "forge-module-system",
    "forge-module-system-api",
    "forge-module-settings",
    "forge-module-task",
    "forge-module-storage",
    "forge-module-messaging",
    "forge-module-messaging-api",
    "forge-module-integrations",
    "forge-module-integrations-api",
    "forge-module-payment",
    "forge-module-payment-api",
    "forge-module-ai",
    "forge-module-ai-api",
    "forge-module-assistant"
)
$sampleModules = @("forge-module-crm", "forge-module-member")
$profileModules = @("forge-module-health", "forge-module-worker")
$ecosystemModules = @(
    "forge-module-distribution",
    "forge-module-distribution-api",
    "forge-module-mall",
    "forge-module-mall-api",
    "forge-module-cms",
    "forge-module-case-analysis"
)

# 1) crates/modules must contain only known module crates
$crateMods = Get-ChildItem "crates/modules" -Directory -ErrorAction SilentlyContinue
$allowed = $coreModules + $sampleModules + $profileModules + $ecosystemModules
foreach ($d in $crateMods) {
    if ($allowed -notcontains $d.Name) {
        Add-Violation "crates/modules/$($d.Name) — unexpected module crate"
    }
}

# 2) No forge-plugin-* crates under crates/ or apps/
Get-ChildItem "crates", "apps" -Recurse -Directory -Filter "forge-plugin-*" -ErrorAction SilentlyContinue |
    ForEach-Object {
        Add-Violation "superseded plugin path must not exist: $($_.FullName.Substring((Get-Location).Path.Length + 1))"
    }

# 3) Forbidden legacy paths — tracked only (`git ls-files`), not local leftovers
foreach ($p in @(
        "crates/plugins",
        "apps/forge-admin/plugins",
        "plugins",
        "crates/capabilities",
        "crates/extensions",
        "apps/forge-admin/extensions",
        "crates/testing/forge-extension-testkit",
        "proto/forge/extension"
    )) {
    if (Has-TrackedContent $p) {
        Add-Violation "forbidden tracked path exists: $p"
    }
}

# 4) Required ownership paths — must be tracked in git
foreach ($p in @(
        "crates/modules/forge-module-system",
        "crates/modules/forge-module-task",
        "crates/modules/forge-module-storage",
        "crates/modules/forge-module-crm",
        "crates/modules/forge-module-health",
        "crates/modules/forge-module-worker",
        "crates/compose/forge-compose",
        "bundles/base.bundle.toml",
        "bundles/admin.bundle.toml",
        "apps/forge-admin/profile.toml",
        "apps/forge-admin/server/src/catalog.rs",
        "apps/api-minimal/profile.toml",
        "apps/worker/profile.toml",
        "bundles/README.md",
        "docs/STANDARDS.md",
        "AGENTS.md"
    )) {
    if (-not (Has-TrackedContent $p)) {
        Add-Violation "missing required tracked path: $p"
    }
}

# 5) Root Cargo.toml must reference the canonical layout
$root = Get-Content "Cargo.toml" -Raw
foreach ($needle in @(
        'crates/modules/forge-module-system',
        'crates/modules/forge-module-task',
        'crates/modules/forge-module-storage',
        'crates/modules/forge-module-integrations',
        'crates/modules/forge-module-integrations-api',
        'crates/modules/forge-module-payment',
        'crates/modules/forge-module-payment-api',
        'crates/modules/forge-module-member',
        'crates/modules/forge-module-crm',
        'crates/modules/forge-module-health',
        'crates/modules/forge-module-worker',
        'crates/compose/forge-compose',
        'apps/forge-admin/server'
    )) {
    if ($root -notmatch [regex]::Escape($needle)) {
        Add-Violation "Cargo.toml members/deps missing path mention: $needle"
    }
}
# api-minimal / worker are profile directories only — never workspace members / Cargo needles.
foreach ($profileDir in @('apps/api-minimal/profile.toml', 'apps/worker/profile.toml')) {
    if (-not (Has-TrackedContent $profileDir)) {
        Add-Violation "missing tracked profile-only path: $profileDir"
    }
}
if ($root -match 'apps/api-minimal"|apps/worker"') {
    Add-Violation "Cargo.toml must not list apps/api-minimal or apps/worker as workspace members"
}
foreach ($banned in @(
        'crates/capabilities/',
        'crates/extensions/',
        'apps/forge-admin/extensions/',
        'crates/plugins/',
        'forge-plugin-',
        'forge-extension-'
    )) {
    if ($root -match [regex]::Escape($banned)) {
        Add-Violation "Cargo.toml still references banned path/name: $banned"
    }
}

# 6) Core modules must not depend on sample business modules
foreach ($cap in $coreModules) {
    $toml = Get-Content "crates/modules/$cap/Cargo.toml" -Raw -ErrorAction SilentlyContinue
    if ($toml -and ($toml -match 'forge-module-crm')) {
        Add-Violation "$cap must not depend on sample business modules"
    }
}

# 7) Product web must declare the sample module pages and keep layered frontend.
# The registry discovers pages with import.meta.glob, so the contract is checked
# against the page modules themselves rather than a generated key list.
$modulesPath = "apps/forge-admin/web/src/modules"
if (-not (Has-TrackedContent $modulesPath)) {
    Add-Violation "missing tracked frontend page modules: $modulesPath"
}
else {
    $metaKeys = (Get-ChildItem $modulesPath -Recurse -Filter meta.ts -ErrorAction SilentlyContinue |
            ForEach-Object { Get-Content $_.FullName -Raw }) -join "`n"
    if ($metaKeys -notmatch 'biz\.crm\.customers') {
        Add-Violation "$modulesPath missing biz.crm.customers (sample module contract)"
    }
    if ($metaKeys -notmatch 'biz\.crm\.customers') {
        Add-Violation "$modulesPath missing biz.crm.customers (CRM module contract)"
    }
}
foreach ($p in @(
        "apps/forge-admin/web/src/spec",
        "apps/forge-admin/web/src/core",
        "apps/forge-admin/web/src/modules",
        "apps/forge-admin/web/src/spec/admin-schema.json"
    )) {
    if (-not (Has-TrackedContent $p)) {
        Add-Violation "missing tracked product frontend layer: $p"
    }
}
foreach ($gone in @(
        "apps/forge-admin/web/src/admin",
        "apps/forge-admin/web/src/shell",
        "apps/forge-admin/web/src/registry.tsx"
    )) {
    if ((Test-Path $gone) -and (Has-TrackedContent $gone)) {
        Add-Violation "tracked legacy frontend path must not exist: $gone"
    }
}
if ((Test-Path "packages") -and (Has-TrackedContent "packages")) {
    Add-Violation "tracked root packages/ must not exist (Admin frontend is inside apps/forge-admin/web)"
}
foreach ($legacy in @(
        "apps/forge-admin/web-shadcn",
        "apps/forge-admin/web-vben",
        "apps/forge-admin/web-soybean",
        "apps/forge-admin/web-tailadmin",
        "templates/minimal-api",
        "templates/worker-service",
        "templates/admin-app"
    )) {
    if ((Test-Path $legacy) -and (Has-TrackedContent $legacy)) {
        Add-Violation "tracked legacy path must not exist: $legacy"
    }
}

# 8) No Extension worldview symbols in product/module Rust
$extHits = Get-ChildItem "crates/modules", "apps", "crates/compose", "crates/tools/forge-cli" -Recurse -Include *.rs -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\(target|node_modules)\\' } |
    Select-String -Pattern 'ExtensionHost|ExtensionManifest|forge_extension_|trait Extension\b' -ErrorAction SilentlyContinue
foreach ($h in @($extHits)) {
    $rel = $h.Path.Substring((Get-Location).Path.Length + 1)
    Add-Violation "Extension worldview symbol in ${rel}:$($h.LineNumber)"
}

# 8b) Public product copy must describe Modules, not a deleted Extension world.
$copyHits = Get-ChildItem "apps/forge-admin/web/src/modules", "apps/forge-admin/web/src/core/i18n/locales", "apps/forge-admin/web/src/pages" -Recurse -Include *.ts,*.tsx -ErrorAction SilentlyContinue |
    Select-String -Pattern '插件化|写插件|compile-time plugins|plugin-first admin' -ErrorAction SilentlyContinue
foreach ($h in @($copyHits)) {
    $rel = $h.Path.Substring((Get-Location).Path.Length + 1)
    Add-Violation "superseded Extension vocabulary in ${rel}:$($h.LineNumber)"
}

# 9) No public host-assembly free functions on modules. Two allowances, both
# structural rather than by name:
#   - route helpers returning RouterContribution / PublicRouterContribution — the
#     host mounts typed Axum trees after services exist;
#   - read-only catalog accessors returning static metadata with no state argument
#     (`system_permission_codes`) — they cannot assemble routes or services.
# Anything that takes host state and hands the host a router / service list still fails.
$assemblyFnPattern = '^\s*pub fn (menu_seeds|permission_codes|audit_resources|default_menu_seeds|system_permission_codes)\b'
$readOnlyCatalogFns = @('system_permission_codes')
$bypassHits = Get-ChildItem "crates/modules" -Recurse -Include *.rs -ErrorAction SilentlyContinue |
    Select-String -Pattern $assemblyFnPattern -ErrorAction SilentlyContinue |
    Where-Object { $readOnlyCatalogFns -notcontains $_.Matches[0].Groups[1].Value }
foreach ($h in @($bypassHits)) {
    $rel = $h.Path.Substring((Get-Location).Path.Length + 1)
    Add-Violation "public assembly bypass in ${rel}:$($h.LineNumber) — $($h.Line.Trim())"
}

# 10) Module Cargo package name must equal directory name (forge-module-*)
foreach ($name in $allowed) {
    $tomlPath = "crates/modules/$name/Cargo.toml"
    if (Test-Path $tomlPath) {
        $pkg = Select-String -Path $tomlPath -Pattern '^\s*name\s*=\s*"([^"]+)"' | Select-Object -First 1
        if (-not $pkg -or $pkg.Matches[0].Groups[1].Value -ne $name) {
            Add-Violation "crates/modules/$name/Cargo.toml package name must be `"$name`""
        }
    }
}

# 11) Admin host must keep thin wiring + catalog fail-closed + seam topo
foreach ($p in @(
        "apps/forge-admin/server/src/wiring/mod.rs",
        "apps/forge-admin/server/src/wiring/modules.rs",
        "apps/forge-admin/server/src/host_services.rs",
        "apps/forge-admin/server/src/module_builds.rs",
        "crates/kernel/forge-kernel/src/module/graph.rs",
        "crates/runtime/forge-jobs/src/contribution.rs"
    )) {
    if (-not (Has-TrackedContent $p)) {
        Add-Violation "missing tracked assembly path: $p"
    }
}
$catalog = Get-Content "apps/forge-admin/server/src/catalog.rs" -Raw -ErrorAction SilentlyContinue
if ($catalog -and $catalog -notmatch 'fn require_feature') {
    Add-Violation "apps/forge-admin/server/src/catalog.rs must define require_feature (profile/feature fail-closed)"
}
$graph = Get-Content "crates/kernel/forge-kernel/src/module/graph.rs" -Raw -ErrorAction SilentlyContinue
if ($graph -and ($graph -notmatch 'requires' -or $graph -notmatch 'provides' -or $graph -notmatch 'MissingSeam')) {
    Add-Violation "forge-kernel graph.rs must topo-sort by Seam requires/provides (MissingSeam)"
}
$jobsLib = Get-Content "crates/runtime/forge-jobs/src/lib.rs" -Raw -ErrorAction SilentlyContinue
if ($jobsLib -and $jobsLib -notmatch 'JobHandlerContribution') {
    Add-Violation "forge-jobs must re-export JobHandlerContribution"
}
$contrib = Get-Content "crates/runtime/forge-admin-runtime/src/contribution.rs" -Raw -ErrorAction SilentlyContinue
if ($contrib -and $contrib -notmatch 'ResourceProviderContribution') {
    Add-Violation "forge-admin-runtime must define ResourceProviderContribution"
}
# Cursor rule must not advertise deleted forge-admin-* module paths
$rule = Get-Content ".cursor/rules/forge-standards.mdc" -Raw -ErrorAction SilentlyContinue
if ($rule -and $rule -match 'forge-admin-system|forge-admin-task|forge-admin-storage|forge-admin-orders|forge-admin-crm') {
    Add-Violation ".cursor/rules/forge-standards.mdc still references forge-admin-* module crate names"
}

# 12) CI must not invoke deleted crate names
$ciHits = Get-ChildItem ".github" -Recurse -File -ErrorAction SilentlyContinue |
    Select-String -Pattern 'cargo\s+(test|check|build|run).*forge-extension-' -ErrorAction SilentlyContinue
foreach ($h in @($ciHits)) {
    $rel = $h.Path.Substring((Get-Location).Path.Length + 1)
    Add-Violation "CI references deleted extension crate in ${rel}:$($h.LineNumber)"
}

# 13) AI authoring structural fixtures (Plan 3B)
# Invoke in-process so Ubuntu pwsh hosts do not depend on Windows `powershell`.
$authoring = Join-Path $PSScriptRoot "ai-authoring/check-scenario.ps1"
if (Test-Path $authoring) {
    & $authoring -Scenario AllFixtures
    if ($LASTEXITCODE -ne 0) {
        Add-Violation "ai-authoring AllFixtures failed"
    }
    & $authoring -Scenario incomplete
    if ($LASTEXITCODE -eq 0) {
        Add-Violation "ai-authoring incomplete scenario must fail (negative harness)"
    } else {
        Write-Host "incomplete negative harness OK (failed as required)"
    }
} else {
    Add-Violation "missing scripts/ai-authoring/check-scenario.ps1"
}

# 14) Optional browser e2e golden path (opt-in; needs running Admin stack)
# Set REQUIRE_E2E=1 when API :3020 + web :5180 are up (see docs/FRONTENDS.md).
if ($env:REQUIRE_E2E -eq "1") {
    Write-Host "== REQUIRE_E2E=1: browser golden path =="
    $e2ePs1 = Join-Path $PSScriptRoot "e2e-admin.ps1"
    $e2eSh = Join-Path $PSScriptRoot "e2e-admin.sh"
    if (Test-Path $e2ePs1) {
        & $e2ePs1
        if ($LASTEXITCODE -ne 0) {
            Add-Violation "REQUIRE_E2E browser golden path failed (e2e-admin.ps1)"
        }
    } elseif (Test-Path $e2eSh) {
        bash $e2eSh
        if ($LASTEXITCODE -ne 0) {
            Add-Violation "REQUIRE_E2E browser golden path failed (e2e-admin.sh)"
        }
    } else {
        Add-Violation "REQUIRE_E2E=1 but scripts/e2e-admin.(ps1|sh) missing"
    }
}

# 15) ADR-024 host thinness soft LOC budgets
$hostWiringBudget = 400
$hostOpenapiBudget = 800
$hostLocAllowlist = @{}
# Mount table carries the ADR-030 application-scope prefix map plus the ADR-031
# tenant/app layers; keep it explicit rather than splitting the routing source.
$hostLocAllowlist["apps/forge-admin/server/src/wiring/route_mount.rs"] = "ADR-030 app scope + ADR-031 mount layers"
$wiringDir = "apps/forge-admin/server/src/wiring"
if (Test-Path $wiringDir) {
    Get-ChildItem $wiringDir -Filter "*.rs" -File | ForEach-Object {
        $rel = $_.FullName.Substring((Get-Location).Path.Length + 1) -replace '\\', '/'
        $lines = @(Get-Content $_.FullName).Count
        if ($lines -gt $hostWiringBudget -and -not $hostLocAllowlist.ContainsKey($rel)) {
            Add-Violation "ADR-024 wiring soft budget: $rel has $lines lines (prefer ≤ $hostWiringBudget); add allowlist + reason or slim"
        }
    }
}
$openapiDir = "apps/forge-admin/server/src/openapi"
if (Test-Path $openapiDir) {
    Get-ChildItem $openapiDir -Filter "*.rs" -File -Recurse | ForEach-Object {
        $rel = $_.FullName.Substring((Get-Location).Path.Length + 1) -replace '\\', '/'
        $lines = @(Get-Content $_.FullName).Count
        if ($lines -gt $hostOpenapiBudget -and -not $hostLocAllowlist.ContainsKey($rel)) {
            Add-Violation "ADR-024 openapi soft budget: $rel has $lines lines (prefer ≤ $hostOpenapiBudget); add allowlist + reason or slim"
        }
    }
}

# 16) Generated module registry and deleted contribution/routing mechanisms
node scripts/check-module-registry.mjs
if ($LASTEXITCODE -ne 0) {
    Add-Violation "generated module registry drift"
}

# 16b) Tenant schema gate (ADR-031 / MT1+)
node scripts/check-tenant-schema.mjs
if ($LASTEXITCODE -ne 0) {
    Add-Violation "tenant schema gate failed"
}
$forbiddenRuntime = Get-ChildItem "crates/kernel/forge-kernel/src/module","crates/adapters/forge-web-axum/src" -Recurse -Filter "*.rs" -ErrorAction SilentlyContinue |
    Select-String -Pattern 'ContributionRegistry|ModuleRegistrar|pub async fn dispatch\(|RequestEnv|ForgeAxumState' -ErrorAction SilentlyContinue
foreach ($hit in @($forbiddenRuntime)) {
    $rel = $hit.Path.Substring((Get-Location).Path.Length + 1)
    Add-Violation "deleted dynamic contribution/routing mechanism remains: ${rel}:$($hit.LineNumber)"
}

if ($violations.Count -gt 0) {
    Write-Host "standards violations:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}

Write-Host "standards OK"
