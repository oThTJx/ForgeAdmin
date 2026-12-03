# Structural standards from docs/STANDARDS.md
# Usage: pwsh scripts/check-standards.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

$violations = @()
function Add-Violation([string]$msg) {
    $script:violations += $msg
}

$coreCapabilities = @("forge-admin-system", "forge-admin-task", "forge-admin-storage")
$extensionInfra = @("forge-extension-api", "forge-extension-host")

# 1) crates/capabilities = core capability modules only (no business extensions)
$crateCaps = Get-ChildItem "crates/capabilities" -Directory -ErrorAction SilentlyContinue
foreach ($d in $crateCaps) {
    if ($coreCapabilities -notcontains $d.Name) {
        Add-Violation "crates/capabilities/$($d.Name) — only system/task/storage allowed (business extensions belong to a host)"
    }
}

# 2) No forge-plugin-* crates under crates/ or apps/
Get-ChildItem "crates", "apps" -Recurse -Directory -Filter "forge-plugin-*" -ErrorAction SilentlyContinue |
    ForEach-Object {
        Add-Violation "superseded plugin path must not exist: $($_.FullName.Substring((Get-Location).Path.Length + 1))"
    }

# 3) Forbidden legacy directories
foreach ($p in @("crates/plugins", "apps/forge-admin/plugins", "plugins")) {
    if (Test-Path $p) {
        Add-Violation "forbidden path exists: $p (use crates/capabilities, crates/extensions, apps/<host>/extensions)"
    }
}

# 4) Required ownership paths
foreach ($p in @(
        "crates/capabilities/forge-admin-system",
        "crates/capabilities/forge-admin-task",
        "crates/capabilities/forge-admin-storage",
        "crates/extensions/forge-extension-api",
        "crates/extensions/forge-extension-host",
        "apps/forge-admin/extensions/forge-admin-orders",
        "apps/forge-admin/extensions/forge-admin-crm",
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
        'crates/capabilities/forge-admin-system',
        'crates/capabilities/forge-admin-task',
        'crates/capabilities/forge-admin-storage',
        'crates/extensions/forge-extension-api',
        'crates/extensions/forge-extension-host',
        'apps/forge-admin/extensions/forge-admin-orders',
        'apps/forge-admin/extensions/forge-admin-crm'
    )) {
    if ($root -notmatch [regex]::Escape($needle)) {
        Add-Violation "Cargo.toml members/deps missing path mention: $needle"
    }
}
if ($root -match 'crates/plugins/' -or $root -match 'apps/forge-admin/plugins/') {
    Add-Violation "Cargo.toml still references superseded plugins/ paths"
}
if ($root -match 'forge-plugin-') {
    Add-Violation "Cargo.toml still references forge-plugin-* package names"
}

# 6) Capability modules must not depend on extension infrastructure
foreach ($cap in $coreCapabilities) {
    $toml = Get-Content "crates/capabilities/$cap/Cargo.toml" -Raw -ErrorAction SilentlyContinue
    if ($toml -and ($toml -match 'forge-extension-api' -or $toml -match 'forge-extension-host')) {
        Add-Violation "$cap must not depend on extension infrastructure"
    }
}

# 7) Product web must register business extension pages and keep layered frontend
$registryPath = "apps/forge-admin/web/src/registry.tsx"
if (-not (Test-Path $registryPath)) {
    Add-Violation "missing frontend registry: $registryPath"
}
else {
    $registry = Get-Content $registryPath -Raw
    if ($registry -notmatch 'biz\.orders') {
        Add-Violation "$registryPath missing biz.orders (sample extension contract)"
    }
    if ($registry -notmatch 'biz\.crm\.customers') {
        Add-Violation "$registryPath missing biz.crm.customers (CRM extension contract)"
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
        "apps/forge-admin/web-tailadmin"
    )) {
    if (Test-Path $legacy) {
        Add-Violation "legacy multi-shell path must not exist: $legacy"
    }
}

if ($violations.Count -gt 0) {
    Write-Host "STANDARDS violations:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}

Write-Host "STANDARDS structural checks OK."
