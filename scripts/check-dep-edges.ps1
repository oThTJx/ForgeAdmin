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

$rules = @{
    "forge-core"      = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs")
    "forge-di"        = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs")
    "forge-lifecycle" = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs")
    "forge-module"    = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs")
    "forge-config"    = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs")
    "forge-context"   = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs")
    "forge-web"       = @("forge-admin", "forge-agent", "forge-jobs", "forge-obs")
    "forge-data"      = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-jobs", "forge-data-postgres", "forge-obs")
    "forge-data-postgres" = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-jobs", "forge-auth", "forge-obs")
    "forge-agent"     = @("forge-web", "forge-web-axum", "forge-admin", "forge-jobs", "forge-obs")
    "forge-jobs"      = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-obs")
    "forge-obs"       = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-jobs", "forge-auth", "forge-data", "forge-data-postgres")
    "forge-auth"      = @("forge-admin", "forge-agent", "forge-jobs", "forge-obs")
    "agent-cli"       = @("forge-web", "forge-web-axum", "forge-admin", "forge-jobs")
    "jobs-cli"        = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent")
    "minimal-kernel"  = @("forge-web", "forge-web-axum", "forge-admin", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs")
    "basic-api"       = @("forge-admin", "forge-agent", "forge-jobs", "forge-data-postgres")
    "forge-api"       = @("forge-web", "forge-web-axum", "forge-auth", "forge-data", "forge-admin", "forge-agent", "forge-jobs", "forge-data-postgres")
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

# ADR-013: auth/admin must compile without web.
Write-Host "Checking forge-auth / forge-admin --no-default-features..."
cargo tree -p forge-auth --no-default-features --depth 1 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error "forge-auth --no-default-features failed"; exit 1 }
$authTree = cargo tree -p forge-auth --no-default-features --prefix none 2>&1 | Out-String
if ($authTree -match "(?m)^forge-web\b") {
    Write-Error "forge-auth --no-default-features still pulls forge-web"
    exit 1
}
cargo tree -p forge-admin --no-default-features --depth 1 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error "forge-admin --no-default-features failed"; exit 1 }
$adminTree = cargo tree -p forge-admin --no-default-features --prefix none 2>&1 | Out-String
if ($adminTree -match "(?m)^forge-web\b") {
    Write-Error "forge-admin --no-default-features still pulls forge-web"
    exit 1
}

Write-Host "ADR-001 dependency edges OK ($($pkgs.Count) workspace packages checked)."
exit 0
