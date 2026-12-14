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

# Host Cargo features must follow modules.toml (commerce owns its Postgres store).
$hostCargo = Get-Content -Raw "apps/forge-admin/server/Cargo.toml"
if ($hostCargo -notmatch '(?m)^module-mall\s*=\s*\[[^\]]*forge-module-mall/postgres') {
    throw "host Cargo.toml: module-mall must enable forge-module-mall/postgres"
}
if ($hostCargo -match '(?m)^default\s*=\s*\[[^\]]*module-mall') {
    throw "host Cargo.toml: default features must not enable module-mall (base strip)"
}

# Generator still owns schema→component_key activation for feature-gated biz surfaces.
# Page implementations live under modules/biz/* (filesystem), not in the generator catalog.
$genSpec = Get-Content -Raw "apps/forge-admin/web/scripts/generate-admin-spec.mjs"
foreach ($needle in @(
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

$mallUi = "apps/forge-admin/web/src/modules/biz/mall/page.tsx"
$distUi = "apps/forge-admin/web/src/modules/biz/distribution/page.tsx"
$affUi = "apps/forge-admin/web/src/modules/biz/affiliate/page.tsx"
if (-not (Test-Path $mallUi)) { throw "missing mall module UI: $mallUi" }
if (-not (Test-Path $distUi)) { throw "missing distribution module UI: $distUi" }
if (-not (Test-Path $affUi)) { throw "missing affiliate module UI: $affUi" }

# Active committed schema is the base strip artifact — must not activate mall/distribution UI.
$schemaPath = "apps/forge-admin/web/src/spec/admin-schema.json"
$activeKeysPath = "apps/forge-admin/web/src/spec/active-keys.ts"
$schema = Get-Content -Raw $schemaPath | ConvertFrom-Json
$resourceIds = @($schema.resources | ForEach-Object { $_.id })
$activeKeys = Get-Content -Raw $activeKeysPath
if ($resourceIds -contains "cms.content") {
    throw "committed admin-schema.json unexpectedly contains cms.content (base strip)"
}
if ($resourceIds -contains "mall.order") {
    throw "committed admin-schema.json unexpectedly contains mall.order (base strip)"
}
if ($resourceIds -contains "distribution.plan") {
    throw "committed admin-schema.json unexpectedly contains distribution.plan (base strip)"
}
if ($resourceIds -contains "affiliate.settlement") {
    throw "committed admin-schema.json unexpectedly contains affiliate.settlement (base strip)"
}
if ($activeKeys -match '"content\.cms"') {
    throw "base active-keys.ts must not activate content.cms"
}
if ($activeKeys -match '"biz\.mall"') {
    throw "base active-keys.ts must not activate biz.mall"
}
if ($activeKeys -match '"biz\.distribution"') {
    throw "base active-keys.ts must not activate biz.distribution"
}
if ($activeKeys -match '"biz\.affiliate"') {
    throw "base active-keys.ts must not activate biz.affiliate"
}

# Source markers: table / columns / route / component for commerce.
$mallLib = Get-Content -Raw "crates/modules/forge-module-mall/src/lib.rs"
foreach ($needle in @(
        'mall_order',
        'buyer_id',
        'total_cents',
        'biz.mall',
        'mall.order'
    )) {
    if ($mallLib -notlike "*$needle*") {
        throw "forge-module-mall missing strip marker: $needle"
    }
}
$mallRoutes = Get-Content -Raw "crates/modules/forge-module-mall/src/routes.rs"
foreach ($needle in @('/admin/mall', '/mall/orders', '/admin/mall/products')) {
    if ($mallRoutes -notlike "*$needle*") {
        throw "forge-module-mall routes missing strip marker: $needle"
    }
}

# --- cargo strip matrix ---
# base: default features (orders/crm/profiles) without mall/distribution/affiliate
Invoke-CargoStripTest -Label "base"
# mall: commerce store + routes (independent of distribution)
Invoke-CargoStripTest -Label "mall" -ExtraFeatures @("module-mall")
# full: mall + affiliate
Invoke-CargoStripTest -Label "full" -ExtraFeatures @("module-mall", "module-cms", "module-affiliate")

Write-Host "check-strip-matrix OK (base + mall + full)." -ForegroundColor Green
