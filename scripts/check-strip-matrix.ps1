# Plan 2 Task 9: strip matrix — base / mall / full feature surfaces.
# Asserts compile-time presence/absence of mall resource, route, table, and UI import wiring.
# Usage: powershell -File scripts/check-strip-matrix.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-CargoStripTest {
    param(
        [Parameter(Mandatory = $true)][string]$Label,
        [string[]]$ExtraFeatures = @()
    )
    Write-Host "=== strip matrix: $Label ===" -ForegroundColor Cyan
    $args = @(
        "test", "-p", "forge-admin-server", "--test", "strip_matrix"
    )
    if ($ExtraFeatures.Count -gt 0) {
        $args += @("--features", ($ExtraFeatures -join ","))
    }
    & cargo @args
    if ($LASTEXITCODE -ne 0) {
        throw "strip_matrix failed for label='$Label' features=[$($ExtraFeatures -join ',')]"
    }
}

# Host Cargo features must follow modules.toml (module-mall includes module-distribution).
$hostCargo = Get-Content -Raw "apps/forge-admin/server/Cargo.toml"
if ($hostCargo -notmatch '(?m)^module-mall\s*=\s*\[[^\]]*module-distribution') {
    throw "host Cargo.toml: module-mall must include module-distribution"
}
if ($hostCargo -match '(?m)^default\s*=\s*\[[^\]]*module-mall') {
    throw "host Cargo.toml: default features must not enable module-mall (base strip)"
}

# Module UI packaging + generated registry catalog (import only when schema lists keys).
$genSpec = Get-Content -Raw "apps/forge-admin/web/scripts/generate-admin-spec.mjs"
foreach ($needle in @(
        'admin/modules/mall/OrderList',
        'admin/modules/distribution/PlanList',
        'admin/modules/affiliate/SettlementList',
        '"mall.order"',
        '"distribution.plan"',
        '"affiliate.settlement"',
        '"biz.mall"',
        '"biz.distribution"',
        '"biz.affiliate"'
    )) {
    if ($genSpec -notlike "*$needle*") {
        throw "generate-admin-spec.mjs missing strip wiring: $needle"
    }
}

$mallUi = "apps/forge-admin/web/src/admin/modules/mall/OrderList.tsx"
$distUi = "apps/forge-admin/web/src/admin/modules/distribution/PlanList.tsx"
$affUi = "apps/forge-admin/web/src/admin/modules/affiliate/SettlementList.tsx"
if (-not (Test-Path $mallUi)) { throw "missing mall module UI: $mallUi" }
if (-not (Test-Path $distUi)) { throw "missing distribution module UI: $distUi" }
if (-not (Test-Path $affUi)) { throw "missing affiliate module UI: $affUi" }

# Active committed schema is the base strip artifact — must not import mall/distribution UI.
$schemaPath = "apps/forge-admin/web/src/spec/admin-schema.json"
$registryPath = "apps/forge-admin/web/src/registry.tsx"
$schema = Get-Content -Raw $schemaPath | ConvertFrom-Json
$resourceIds = @($schema.resources | ForEach-Object { $_.id })
$registry = Get-Content -Raw $registryPath
if ($resourceIds -contains "mall.order") {
    throw "committed admin-schema.json unexpectedly contains mall.order (base strip)"
}
if ($resourceIds -contains "distribution.plan") {
    throw "committed admin-schema.json unexpectedly contains distribution.plan (base strip)"
}
if ($resourceIds -contains "affiliate.settlement") {
    throw "committed admin-schema.json unexpectedly contains affiliate.settlement (base strip)"
}
if ($registry -match 'admin/modules/mall') {
    throw "base registry.tsx must not import admin/modules/mall"
}
if ($registry -match 'admin/modules/distribution') {
    throw "base registry.tsx must not import admin/modules/distribution"
}
if ($registry -match 'admin/modules/affiliate') {
    throw "base registry.tsx must not import admin/modules/affiliate"
}

# Source markers: table / columns / route / component for mall.
$mallLib = Get-Content -Raw "crates/modules/forge-module-mall/src/lib.rs"
foreach ($needle in @(
        'mall_order',
        'buyer_id',
        'total_cents',
        'accrual_id',
        '/admin/mall',
        'biz.mall',
        'mall.order'
    )) {
    if ($mallLib -notlike "*$needle*") {
        throw "forge-module-mall missing strip marker: $needle"
    }
}

# --- cargo strip matrix ---
# base: default features (orders/crm/profiles) without mall/distribution/affiliate
Invoke-CargoStripTest -Label "base"
# mall: pulls module-distribution via Cargo feature edge
Invoke-CargoStripTest -Label "mall" -ExtraFeatures @("module-mall")
# full: mall + affiliate (both consume distribution)
Invoke-CargoStripTest -Label "full" -ExtraFeatures @("module-mall", "module-affiliate")

Write-Host "check-strip-matrix OK (base + mall + full)." -ForegroundColor Green
