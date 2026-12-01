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
$plugins = @(
    "forge-plugin-api", "forge-plugin-system", "forge-plugin-task",
    "forge-plugin-storage", "forge-plugin-orders", "forge-plugin-crm",
    "forge-admin-server"
)
$apps = @(
    "forge-admin-server", "forge-plugin-orders", "forge-plugin-crm",
    "agent-cli", "jobs-cli", "minimal-kernel", "forge-api", "golden-path"
)
$adapters = @("forge-web-axum", "forge-data-postgres")
$dbDrivers = @("sqlx", "redis", "diesel", "sea-orm", "tokio-postgres", "postgres", "mysql", "rusqlite")
$uiFrameworks = @("leptos", "yew", "dioxus", "egui", "iced", "tauri")
$frameworkNoPlugins = $capability + $plugins + @("forge-contracts", "forge-testkit")

$rules = @{
    # Contracts stay free of runtimes, adapters, apps, drivers, and UI stacks.
    "forge-contracts"     = $capability + $adapters + $plugins + $apps + $dbDrivers + $uiFrameworks + @("forge-testkit")
    "forge-kernel"        = $frameworkNoPlugins + $adapters + $apps
    "forge-web"           = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $plugins
    "forge-config"        = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data", "forge-data-postgres") + $plugins + $apps
    "forge-data"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres", "forge-obs") + $plugins
    "forge-data-postgres" = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-obs") + $plugins
    "forge-agent"         = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs", "forge-obs") + $plugins
    "forge-jobs"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-obs") + $plugins
    "forge-obs"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-data", "forge-data-postgres") + $plugins
    "forge-auth"          = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $plugins
    "forge-admin-runtime" = $plugins
    # Plan 03 will also ban forge-admin-runtime / forge-web once Admin specs live in contracts.
    "forge-plugin-api"    = @(
        "forge-data", "forge-data-postgres", "forge-jobs", "forge-agent", "forge-obs", "forge-config",
        "forge-plugin-system", "forge-plugin-task", "forge-plugin-storage",
        "forge-plugin-orders", "forge-plugin-crm", "forge-admin-server"
    ) + $apps
    # Product builtins must not depend on business samples.
    "forge-plugin-system" = @("forge-plugin-orders", "forge-plugin-crm", "forge-plugin-task", "forge-plugin-storage", "forge-admin-server")
    "forge-plugin-task"   = @("forge-plugin-orders", "forge-plugin-crm", "forge-plugin-system", "forge-plugin-storage", "forge-admin-server")
    "forge-plugin-storage"= @("forge-plugin-orders", "forge-plugin-crm", "forge-plugin-system", "forge-plugin-task", "forge-admin-server")
    "forge-plugin-orders" = @("forge-plugin-system", "forge-plugin-task", "forge-plugin-storage", "forge-plugin-crm", "forge-admin-server")
    "forge-plugin-crm"    = @("forge-plugin-system", "forge-plugin-task", "forge-plugin-storage", "forge-plugin-orders", "forge-admin-server")
    "agent-cli"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs") + $plugins
    "jobs-cli"            = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent") + $plugins
    "minimal-kernel"      = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs") + $plugins
    "forge-api"           = @("forge-web", "forge-web-axum", "forge-auth", "forge-data", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres") + $plugins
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
