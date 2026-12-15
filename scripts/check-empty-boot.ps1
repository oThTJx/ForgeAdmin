# Empty-database boot gate: fresh Postgres -> migrate up (Job) -> verify ->
# boot the API -> /ready -> status. Fails closed on any drift or pending work.
param([switch]$Keep, [switch]$Build)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$project = "forge-ci"
$compose = @("compose", "-p", $project, "--project-directory", $root, "-f", "$root/deploy/compose.yml", "-f", "$root/deploy/compose.ci.yml")
function Invoke-Compose {
    & docker @compose @args
    if ($LASTEXITCODE -ne 0) { throw "docker compose failed: $args" }
}
try {
    if ($Build) { Invoke-Compose build api }
    Invoke-Compose up -d postgres redis
    $healthy = $false
    for ($i = 0; $i -lt 60; $i++) {
        $status = docker inspect -f '{{.State.Health.Status}}' "$project-postgres-1" 2>$null
        if ($status -eq "healthy") { $healthy = $true; break }
        Start-Sleep -Seconds 1
    }
    if (-not $healthy) { throw "postgres did not become healthy" }

    Invoke-Compose run --rm --no-deps -e FORGE_MIGRATION_MODE=boot api forge-admin migrate up
    Invoke-Compose run --rm --no-deps -e FORGE_MIGRATION_MODE=verify api forge-admin migrate verify
    # Pods run read-only: fail closed on pending/drift.
    $env:FORGE_MIGRATION_MODE = "verify"
    Invoke-Compose up -d api

    $ready = $false
    for ($i = 0; $i -lt 120; $i++) {
        try {
            $status = docker inspect -f '{{.State.Health.Status}}' "$project-api-1" 2>$null
            if ($status -eq "healthy") { $ready = $true; break }
            if ($status -eq "unhealthy") { throw "api reported unhealthy" }
        } catch {
            if ($_.Exception.Message -like "*unhealthy*") { throw }
        }
        Start-Sleep -Seconds 1
    }
    if (-not $ready) { throw "api /ready did not become ready" }
    docker exec "$project-api-1" forge-admin migrate status
    Write-Host "EMPTY BOOT OK"
}
finally {
    Remove-Item Env:FORGE_MIGRATION_MODE -ErrorAction SilentlyContinue
    if (-not $Keep) {
        & docker @compose down -v --remove-orphans | Out-Null
    }
}
