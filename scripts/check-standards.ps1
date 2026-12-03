# Structural standards from docs/STANDARDS.md (Module / Bundle / Profile).
# Usage: pwsh scripts/check-standards.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

$violations = @()
function Add-Violation([string]$msg) {
    $script:violations += $msg
}

$coreModules = @("forge-module-system", "forge-module-task", "forge-module-storage")
$sampleModules = @("forge-module-orders", "forge-module-crm")

# 1) crates/modules must contain only known module crates
$crateMods = Get-ChildItem "crates/modules" -Directory -ErrorAction SilentlyContinue
$allowed = $coreModules + $sampleModules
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

# 3) Forbidden legacy directories
foreach ($p in @(
        "crates/plugins",
        "apps/forge-admin/plugins",
        "plugins",
        "crates/capabilities",
        "crates/extensions",
        "apps/forge-admin/extensions",
        "crates/testing/forge-extension-testkit"
    )) {
    if (Test-Path $p) {
        Add-Violation "forbidden path exists: $p"
    }
}

# 4) Required ownership paths
foreach ($p in @(
        "crates/modules/forge-module-system",
        "crates/modules/forge-module-task",
        "crates/modules/forge-module-storage",
        "crates/modules/forge-module-orders",
        "crates/modules/forge-module-crm",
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
    if (-not (Test-Path $p)) {
        Add-Violation "missing required path: $p"
    }
}

# 5) Root Cargo.toml must reference the canonical layout
$root = Get-Content "Cargo.toml" -Raw
foreach ($needle in @(
        'crates/modules/forge-module-system',
        'crates/modules/forge-module-task',
        'crates/modules/forge-module-storage',
        'crates/modules/forge-module-orders',
        'crates/modules/forge-module-crm',
        'crates/compose/forge-compose',
        'apps/api-minimal',
        'apps/worker'
    )) {
    if ($root -notmatch [regex]::Escape($needle)) {
        Add-Violation "Cargo.toml members/deps missing path mention: $needle"
    }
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
    if ($toml -and ($toml -match 'forge-module-orders' -or $toml -match 'forge-module-crm')) {
        Add-Violation "$cap must not depend on sample business modules"
    }
}

# 7) Product web must register sample module pages and keep layered frontend
$registryPath = "apps/forge-admin/web/src/registry.tsx"
if (-not (Test-Path $registryPath)) {
    Add-Violation "missing frontend registry: $registryPath"
}
else {
    $registry = Get-Content $registryPath -Raw
    if ($registry -notmatch 'biz\.orders') {
        Add-Violation "$registryPath missing biz.orders (sample module contract)"
    }
    if ($registry -notmatch 'biz\.crm\.customers') {
        Add-Violation "$registryPath missing biz.crm.customers (CRM module contract)"
    }
}
foreach ($p in @(
        "apps/forge-admin/web/src/spec",
        "apps/forge-admin/web/src/admin",
        "apps/forge-admin/web/src/spec/admin-schema.json"
    )) {
    if (-not (Test-Path $p)) {
        Add-Violation "missing product frontend layer: $p"
    }
}
if (Test-Path "packages") {
    Add-Violation "root packages/ must not exist (Admin frontend is inside apps/forge-admin/web)"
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
    if (Test-Path $legacy) {
        Add-Violation "legacy path must not exist: $legacy"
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

# 9) No public host-assembly free functions on modules
$bypassHits = Get-ChildItem "crates/modules" -Recurse -Include *.rs -ErrorAction SilentlyContinue |
    Select-String -Pattern '^\s*pub fn (menu_seeds|permission_codes|protected_routes|public_routes|audit_resources|default_menu_seeds|system_permission_codes)\b' -ErrorAction SilentlyContinue
foreach ($h in @($bypassHits)) {
    $rel = $h.Path.Substring((Get-Location).Path.Length + 1)
    Add-Violation "public assembly bypass in ${rel}:$($h.LineNumber) — $($h.Line.Trim())"
}

if ($violations.Count -gt 0) {
    Write-Host "standards violations:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}

Write-Host "standards OK"
