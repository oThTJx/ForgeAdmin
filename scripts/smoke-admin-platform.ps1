# Platform-level Admin smoke without requiring a live Postgres product boot.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== admin schema artifact =="
if (-not (Test-Path apps/forge-admin/web/src/spec/admin-schema.json)) {
    throw "missing apps/forge-admin/web/src/spec/admin-schema.json"
}

Write-Host "== admin runtime focused suites =="
cargo test -q -p forge-admin-runtime --test meta --test actions --test relations
if ($LASTEXITCODE -ne 0) { throw "admin runtime suites failed" }

Write-Host "== frontend isolation =="
powershell -NoProfile -File scripts/check-frontend-isolation.ps1
if ($LASTEXITCODE -ne 0) { throw "frontend isolation failed" }

Write-Host "== forge-admin-server check =="
cargo check -q -p forge-admin-server
if ($LASTEXITCODE -ne 0) { throw "forge-admin-server check failed" }

Write-Host "smoke-admin-platform OK"
