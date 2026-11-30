# Structural standards from docs/STANDARDS.md
# Usage: pwsh scripts/check-standards.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

$violations = @()

function Add-Violation([string]$msg) {
    $script:violations += $msg
}

# 1) crates/plugins must only contain forge-plugin-api (+ README)
$cratePlugins = Get-ChildItem "crates/plugins" -Directory -ErrorAction SilentlyContinue
foreach ($d in $cratePlugins) {
    if ($d.Name -ne "forge-plugin-api") {
        Add-Violation "crates/plugins/$($d.Name) — only forge-plugin-api allowed under crates/plugins"
    }
}

# 2) Business-looking plugins must not live under crates/
Get-ChildItem "crates" -Recurse -Directory -Filter "forge-plugin-*" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\crates\\plugins\\forge-plugin-api' } |
    ForEach-Object {
        Add-Violation "unexpected plugin crate path: $($_.FullName.Substring((Get-Location).Path.Length + 1))"
    }

# 3) Required ownership directories
foreach ($p in @(
        "crates/plugins/forge-plugin-api",
        "apps/forge-admin/plugins/forge-plugin-system",
        "apps/forge-admin/plugins/forge-plugin-task",
        "apps/forge-admin/plugins/forge-plugin-storage",
        "plugins/forge-plugin-orders",
        "plugins/forge-plugin-crm",
        "docs/STANDARDS.md",
        "AGENTS.md"
    )) {
    if (-not (Test-Path $p)) {
        Add-Violation "missing required path: $p"
    }
}

# 4) Root Cargo.toml members must reference new plugin paths
$root = Get-Content "Cargo.toml" -Raw
foreach ($needle in @(
        'apps/forge-admin/plugins/forge-plugin-system',
        'plugins/forge-plugin-orders',
        'plugins/forge-plugin-crm',
        'crates/plugins/forge-plugin-api'
    )) {
    if ($root -notmatch [regex]::Escape($needle)) {
        Add-Violation "Cargo.toml members/deps missing path mention: $needle"
    }
}
if ($root -match 'crates/plugins/forge-plugin-orders' -or $root -match 'crates/plugins/forge-plugin-system') {
    Add-Violation "Cargo.toml still points business/builtin plugins under crates/plugins"
}

# 5) Frontend registry must exist for orders sample keys (when sample present)
$registry = Get-Content "apps/forge-admin/web/src/plugins/registry.tsx" -Raw
if ($registry -notmatch 'biz\.orders') {
    Add-Violation "web registry missing biz.orders keys (sample plugin contract)"
}

if ($violations.Count -gt 0) {
    Write-Host "STANDARDS violations:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}

Write-Host "STANDARDS structural checks OK."
