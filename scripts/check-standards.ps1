# Structural standards from docs/STANDARDS.md
# Usage: pwsh scripts/check-standards.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

$violations = @()
function Add-Violation([string]$msg) {
    $script:violations += $msg
}

$corePlugins = @("forge-plugin-api", "forge-plugin-system", "forge-plugin-task", "forge-plugin-storage")

# 1) crates/plugins = contract + core allowlist only (no business plugins)
$cratePlugins = Get-ChildItem "crates/plugins" -Directory -ErrorAction SilentlyContinue
foreach ($d in $cratePlugins) {
    if ($corePlugins -notcontains $d.Name) {
        Add-Violation "crates/plugins/$($d.Name) — only api/system/task/storage allowed (business plugins belong to a host)"
    }
}

# 2) Any forge-plugin-* crate under crates/ must be in the core allowlist
Get-ChildItem "crates" -Recurse -Directory -Filter "forge-plugin-*" -ErrorAction SilentlyContinue |
    ForEach-Object {
        if ($corePlugins -notcontains $_.Name) {
            Add-Violation "unexpected plugin crate path: $($_.FullName.Substring((Get-Location).Path.Length + 1))"
        }
    }

# 3) Required ownership paths; root plugins/ is forbidden
foreach ($p in @(
        "crates/plugins/forge-plugin-api",
        "crates/plugins/forge-plugin-system",
        "crates/plugins/forge-plugin-task",
        "crates/plugins/forge-plugin-storage",
        "apps/forge-admin/plugins/forge-plugin-orders",
        "apps/forge-admin/plugins/forge-plugin-crm",
        "docs/STANDARDS.md",
        "AGENTS.md"
    )) {
    if (-not (Test-Path $p)) {
        Add-Violation "missing required path: $p"
    }
}
if (Test-Path "plugins") {
    Add-Violation "root plugins/ is forbidden; core plugins live in crates/plugins, business plugins in apps/<host>/plugins"
}

# 4) Root Cargo.toml must reference the canonical layout
$root = Get-Content "Cargo.toml" -Raw
foreach ($needle in @(
        'crates/plugins/forge-plugin-api',
        'crates/plugins/forge-plugin-system',
        'crates/plugins/forge-plugin-task',
        'crates/plugins/forge-plugin-storage',
        'apps/forge-admin/plugins/forge-plugin-orders',
        'apps/forge-admin/plugins/forge-plugin-crm'
    )) {
    if ($root -notmatch [regex]::Escape($needle)) {
        Add-Violation "Cargo.toml members/deps missing path mention: $needle"
    }
}
if ($root -match 'apps/forge-admin/plugins/forge-plugin-(system|task|storage)') {
    Add-Violation "Cargo.toml still points core plugins under apps/forge-admin/plugins"
}

# 5) Every shipped shell must register the business plugin pages
$registries = @(
    "apps/forge-admin/web/src/plugins/registry.tsx",
    "apps/forge-admin/web-shadcn/src/registry.tsx",
    "apps/forge-admin/web-vben/src/registry.ts",
    "apps/forge-admin/web-soybean/src/registry.ts",
    "apps/forge-admin/web-tailadmin/src/registry.tsx"
)
foreach ($registryPath in $registries) {
    if (-not (Test-Path $registryPath)) {
        Add-Violation "missing frontend registry: $registryPath"
        continue
    }
    $registry = Get-Content $registryPath -Raw
    if ($registry -notmatch 'biz\.orders') {
        Add-Violation "$registryPath missing biz.orders (sample plugin contract)"
    }
    if ($registry -notmatch 'biz\.crm\.customers') {
        Add-Violation "$registryPath missing biz.crm.customers (CRM plugin contract)"
    }
}

if ($violations.Count -gt 0) {
    Write-Host "STANDARDS violations:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}

Write-Host "STANDARDS structural checks OK."
