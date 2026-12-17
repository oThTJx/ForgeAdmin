# Plan 2 Task 9: strip matrix — base / mall / full feature surfaces.
# Asserts compile-time presence/absence of mall resource, route, table, and UI import wiring.
# Usage: powershell -File scripts/check-strip-matrix.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-CargoStripTest {
    param(
        [Parameter(Mandatory = $true)][string]$Label,
        [string[]]$ExtraFeatures = @(),
        [switch]$NoDefaultFeatures
    )
    Write-Host "=== strip matrix: $Label ===" -ForegroundColor Cyan
    $args = @(
        "test", "-p", "forge-admin-server", "--test", "strip_matrix"
    )
    if ($NoDefaultFeatures.IsPresent) {
        $args += "--no-default-features"
    }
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
# The Admin product ships commerce by default (bundles/commerce.bundle.toml);
# base strip is proven with --no-default-features in the matrix below.
foreach ($feature in @("module-distribution", "module-mall", "module-cms")) {
    if ($hostCargo -notmatch "(?ms)^default\s*=\s*\[[^\]]*`"$feature`"") {
        throw "host Cargo.toml: default features must enable $feature (Admin commerce product)"
    }
}

# sku-active-keys.mjs owns schema→component_key activation for feature-gated biz surfaces.
# Page implementations live under modules/biz/* (filesystem), not in the generator catalog.
$skuActiveKeys = Get-Content -Raw "apps/forge-admin/web/scripts/sku-active-keys.mjs"
foreach ($needle in @(
        '"mall.order"',
        '"biz.mall"',
        '"biz.distribution"'
    )) {
    if ($skuActiveKeys -notlike "*$needle*") {
        throw "sku-active-keys.mjs missing strip wiring: $needle"
    }
}

$mallUi = "apps/forge-admin/web/src/modules/biz/mall/page.tsx"
$distUi = "apps/forge-admin/web/src/modules/biz/distribution/page.tsx"
if (-not (Test-Path $mallUi)) { throw "missing mall module UI: $mallUi" }
if (-not (Test-Path $distUi)) { throw "missing distribution module UI: $distUi" }
if (Test-Path "apps/forge-admin/web/src/modules/biz/affiliate") {
    throw "affiliate UI must stay deleted"
}

# Active committed schema is the Admin commerce artifact — it must activate the
# commerce surfaces (drift guard against an accidental base-strip export).
$schemaPath = "apps/forge-admin/web/src/spec/admin-schema.json"
$activeKeysPath = "apps/forge-admin/web/src/spec/active-keys.ts"
$schema = Get-Content -Raw $schemaPath | ConvertFrom-Json
$resourceIds = @($schema.resources | ForEach-Object { $_.id })
$activeKeys = Get-Content -Raw $activeKeysPath
foreach ($resourceId in @("cms.content", "mall.order")) {
    if ($resourceIds -notcontains $resourceId) {
        throw "committed admin-schema.json missing $resourceId (Admin commerce product)"
    }
}
if ($resourceIds -contains "distribution.plan") {
    throw "distribution.plan AdminResource was removed; schema must not revive it"
}
foreach ($key in @("content.cms", "biz.mall", "biz.distribution")) {
    if ($activeKeys -notmatch [regex]::Escape("`"$key`"")) {
        throw "active-keys.ts must activate $key for the Admin commerce product"
    }
}

# Source markers: table / columns / route / component for commerce.
$mallLib = Get-Content -Raw "crates/modules/app/forge-module-mall/src/lib.rs"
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
$mallRoutes = Get-Content -Raw "crates/modules/app/forge-module-mall/src/routes/mod.rs"
foreach ($needle in @('/admin/mall', '/mall/orders', '/admin/mall/products')) {
    if ($mallRoutes -notlike "*$needle*") {
        throw "forge-module-mall routes missing strip marker: $needle"
    }
}

# Platform profile: [compile].features must cover every enabled bundle module.
node scripts/build-profile.mjs --check apps/forge-admin/profile.toml
if ($LASTEXITCODE -ne 0) { throw "platform profile does not cover bundle modules" }

# Commerce SKU profile: no console; compile set covers base + commerce bundles.
node scripts/build-profile.mjs --check apps/forge-admin/profile.commerce.toml
if ($LASTEXITCODE -ne 0) { throw "commerce profile does not cover bundle modules" }
$commerceFeatures = @(
    (node scripts/build-profile.mjs --print-features apps/forge-admin/profile.commerce.toml) -split ',' |
        ForEach-Object { $_.Trim() } |
        Where-Object { $_ }
)
if ($commerceFeatures.Count -eq 0) { throw "commerce profile features empty" }

# --- cargo strip matrix ---
# base strip: no optional features at all (proves commerce can still be trimmed)
Invoke-CargoStripTest -Label "base-strip" -NoDefaultFeatures
# mall: commerce store + routes (independent of distribution)
Invoke-CargoStripTest -Label "mall" -ExtraFeatures @("module-mall")
# full: mall + cms (+ distribution remains feature-gated in the commerce bundle)
Invoke-CargoStripTest -Label "full" -ExtraFeatures @("module-mall", "module-cms", "module-distribution")
# commerce SKU: product private-delivery feature set (console absent)
Invoke-CargoStripTest -Label "commerce-sku" -NoDefaultFeatures -ExtraFeatures $commerceFeatures

# profile_compile: no-console fail-closed Err arms under the commerce SKU feature set.
Write-Host "=== profile_compile: commerce-sku ===" -ForegroundColor Cyan
& cargo test -p forge-admin-server --test profile_compile --no-default-features --features ($commerceFeatures -join ",")
if ($LASTEXITCODE -ne 0) {
    throw "profile_compile failed under commerce SKU features"
}

Write-Host "check-strip-matrix OK (base-strip + mall + full + commerce-sku)." -ForegroundColor Green
