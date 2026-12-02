# Admin load harness (Plan 06 Task 5). Windows twin of load-admin.sh.
param(
    [switch]$DryRun,
    [int]$Rows = $(if ($env:FORGE_LOAD_ROWS) { [int]$env:FORGE_LOAD_ROWS } else { 1000000 })
)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== forge-bench compile =="
cargo bench -p forge-bench --no-run
if ($LASTEXITCODE -ne 0) { throw "cargo bench --no-run failed" }

if ($DryRun) {
    Write-Host "load-admin dry-run OK (rows would be $Rows)"
    exit 0
}

Write-Host "== reliability suite =="
cargo test -p forge-bench --test reliability
if ($LASTEXITCODE -ne 0) { throw "reliability tests failed" }

Write-Host "Full $Rows-row list profile is documented in docs/superpowers/baselines/2026-12-01-platform-performance.md"
Write-Host "Run: cargo bench -p forge-bench --bench admin_query"
Write-Host "load-admin OK"
