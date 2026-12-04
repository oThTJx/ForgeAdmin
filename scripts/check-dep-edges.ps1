# ADR-001 / ADR-021: forbid Kernel→Module cycles and Extension* revival.
# Usage: pwsh scripts/check-dep-edges.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

$metaJson = cargo metadata --format-version 1 --no-deps 2>&1
if ($LASTEXITCODE -ne 0) {
    Write-Error "cargo metadata failed: $metaJson"
}

$meta = $metaJson | ConvertFrom-Json
$pkgs = @{}
foreach ($p in $meta.packages) {
    if ($p.source) { continue }
    $deps = @(
        $p.dependencies |
            Where-Object {
                -not $_.optional -and
                $_.kind -ne 'dev' -and
                $_.kind -ne 'build'
            } |
            ForEach-Object { $_.name }
    )
    $pkgs[$p.name] = $deps
}

$capability = @(
    "forge-web", "forge-web-axum", "forge-config", "forge-admin-runtime", "forge-agent",
    "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs"
)
$adminModules = @(
    "forge-module-system", "forge-module-task", "forge-module-storage",
    "forge-module-orders", "forge-module-crm", "forge-admin-server"
)
$profileModules = @("forge-module-health", "forge-module-worker")
$apps = @(
    "forge-admin-server", "forge-module-orders", "forge-module-crm",
    "forge-module-health", "forge-module-worker",
    "agent-cli", "jobs-cli", "minimal-kernel", "forge-api", "golden-path"
)
$adapters = @("forge-web-axum", "forge-data-postgres", "forge-auth-oidc", "forge-auth-saml")
$dbDrivers = @("sqlx", "redis", "diesel", "sea-orm", "tokio-postgres", "postgres", "mysql", "rusqlite")
$uiFrameworks = @("leptos", "yew", "dioxus", "egui", "iced", "tauri")
$extensionDead = @(
    "forge-extension-api", "forge-extension-host", "forge-extension-remote", "forge-extension-testkit"
)
$frameworkNoHost = $capability + $adminModules + $profileModules + @("forge-contracts", "forge-testkit", "forge-compose")

$rules = @{
    "forge-contracts"     = $capability + $adapters + $adminModules + $profileModules + $apps + $dbDrivers + $uiFrameworks + $extensionDead + @("forge-testkit", "forge-compose")
    "forge-kernel"        = $frameworkNoHost + $adapters + $apps + $extensionDead
    "forge-compose"       = $adminModules + $apps + $extensionDead + @("forge-web", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data")
    "forge-web"           = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
    "forge-config"        = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules + $apps + $extensionDead
    "forge-data"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres", "forge-obs") + $adminModules + $extensionDead
    "forge-data-postgres" = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-obs") + $adminModules + $extensionDead
    "forge-agent"         = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
    "forge-jobs"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-obs") + $adminModules + $extensionDead
    "forge-obs"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules + $extensionDead
    "forge-auth"          = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
    "forge-admin-runtime" = $adminModules + $extensionDead
    "forge-module-system"  = @("forge-module-orders", "forge-module-crm", "forge-module-task", "forge-module-storage", "forge-admin-server") + $extensionDead
    "forge-module-task"    = @("forge-module-orders", "forge-module-crm", "forge-module-system", "forge-module-storage", "forge-admin-server") + $extensionDead
    "forge-module-storage" = @("forge-module-orders", "forge-module-crm", "forge-module-system", "forge-module-task", "forge-admin-server") + $extensionDead
    "forge-module-orders"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-crm", "forge-admin-server") + $extensionDead
    "forge-module-crm"     = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-orders", "forge-admin-server") + $extensionDead
    "forge-module-health"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-orders", "forge-module-crm", "forge-module-worker", "forge-admin-server") + $extensionDead
    "forge-module-worker"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-orders", "forge-module-crm", "forge-module-health", "forge-admin-server") + $extensionDead
    "agent-cli"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs") + $adminModules + $extensionDead
    "jobs-cli"            = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent") + $adminModules + $extensionDead
    "minimal-kernel"      = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs") + $adminModules + $extensionDead
    "forge-api"           = @("forge-web", "forge-web-axum", "forge-auth", "forge-data", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres") + $adminModules + $extensionDead
    # 0.2 MCP: AdminResourceSpec path only — no modules/apps; Capability catalog packages banned when they appear.
    "forge-mcp"           = $adminModules + $apps + $extensionDead + @("forge-agent", "forge-jobs", "forge-obs", "forge-compose", "forge-capability-catalog", "forge-capabilities")
}

$violations = @()
foreach ($pkg in $rules.Keys) {
    if (-not $pkgs.ContainsKey($pkg)) { continue }
    $actual = $pkgs[$pkg]
    foreach ($banned in $rules[$pkg]) {
        if ($actual -contains $banned) {
            $violations += "$pkg → $banned"
        }
    }
}

# Any local package still depending on deleted Extension crates is a hard fail.
foreach ($pkg in $pkgs.Keys) {
    foreach ($dead in $extensionDead) {
        if ($pkgs[$pkg] -contains $dead) {
            $violations += "$pkg → $dead (Extension worldview deleted)"
        }
    }
}

# 0.2 MCP must not reference Capability catalog types (Plan 1) in source.
$mcpRoot = "crates/tools/forge-mcp"
if (Test-Path $mcpRoot) {
    $hits = Get-ChildItem -Path $mcpRoot -Recurse -Include *.rs -ErrorAction SilentlyContinue |
        Select-String -Pattern 'CapabilityCatalog|forge_capability' -ErrorAction SilentlyContinue
    if ($hits) {
        foreach ($h in $hits) {
            $violations += "forge-mcp source references Capability catalog: $($h.Path):$($h.LineNumber)"
        }
    }
}

if ($violations.Count -gt 0) {
    Write-Host "ADR-001 dependency edge violations:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}

Write-Host "ADR-001 dependency edges OK ($($pkgs.Count) local packages)."
