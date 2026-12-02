# ADR-001: forbid Kernel→Capability and cross-capability cycles.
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
    # Only non-optional, non-dev/build Cargo deps count as hard edges
    # (optional/features and [dev-dependencies] are opt-in).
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
    "forge-extension-api", "forge-extension-host",
    "forge-admin-system", "forge-admin-task", "forge-admin-storage",
    "forge-admin-orders", "forge-admin-crm", "forge-admin-server"
)
$apps = @(
    "forge-admin-server", "forge-admin-orders", "forge-admin-crm",
    "agent-cli", "jobs-cli", "minimal-kernel", "forge-api", "golden-path"
)
$adapters = @("forge-web-axum", "forge-data-postgres", "forge-auth-oidc", "forge-auth-saml")
$dbDrivers = @("sqlx", "redis", "diesel", "sea-orm", "tokio-postgres", "postgres", "mysql", "rusqlite")
$uiFrameworks = @("leptos", "yew", "dioxus", "egui", "iced", "tauri")
$frameworkNoHost = $capability + $adminModules + @("forge-contracts", "forge-testkit")

$rules = @{
    # Contracts stay free of runtimes, adapters, apps, drivers, and UI stacks.
    "forge-contracts"     = $capability + $adapters + $adminModules + $apps + $dbDrivers + $uiFrameworks + @("forge-testkit")
    "forge-kernel"        = $frameworkNoHost + $adapters + $apps + @("forge-extension-api", "forge-extension-host")
    "forge-web"           = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules
    "forge-config"        = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules + $apps
    "forge-data"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres", "forge-obs") + $adminModules
    "forge-data-postgres" = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-obs") + $adminModules
    "forge-agent"         = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs", "forge-obs") + $adminModules
    "forge-jobs"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-obs") + $adminModules
    "forge-obs"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules
    "forge-auth"          = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules
    "forge-admin-runtime" = $adminModules
    # Extension API stays free of capabilities, host apps, and heavy runtimes.
    "forge-extension-api" = @(
        "forge-data", "forge-data-postgres", "forge-jobs", "forge-agent", "forge-obs", "forge-config",
        "forge-admin-system", "forge-admin-task", "forge-admin-storage",
        "forge-admin-orders", "forge-admin-crm", "forge-admin-server", "forge-extension-host"
    ) + $apps
    # Core capability modules must not depend on extension infra or business samples.
    "forge-admin-system"  = @("forge-extension-api", "forge-extension-host", "forge-admin-orders", "forge-admin-crm", "forge-admin-task", "forge-admin-storage", "forge-admin-server")
    "forge-admin-task"    = @("forge-extension-api", "forge-extension-host", "forge-admin-orders", "forge-admin-crm", "forge-admin-system", "forge-admin-storage", "forge-admin-server")
    "forge-admin-storage" = @("forge-extension-api", "forge-extension-host", "forge-admin-orders", "forge-admin-crm", "forge-admin-system", "forge-admin-task", "forge-admin-server")
    "forge-admin-orders"  = @("forge-admin-system", "forge-admin-task", "forge-admin-storage", "forge-admin-crm", "forge-admin-server", "forge-extension-host")
    "forge-admin-crm"     = @("forge-admin-system", "forge-admin-task", "forge-admin-storage", "forge-admin-orders", "forge-admin-server", "forge-extension-host")
    "agent-cli"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs") + $adminModules
    "jobs-cli"            = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent") + $adminModules
    "minimal-kernel"      = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs") + $adminModules
    "forge-api"           = @("forge-web", "forge-web-axum", "forge-auth", "forge-data", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres") + $adminModules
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

if ($violations.Count -gt 0) {
    Write-Host "ADR-001 dependency edge violations:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}

Write-Host "ADR-001 dependency edges OK ($($pkgs.Count) local packages)."
