# Multi-instance / concurrency reliability gate (Plan 06 Task 5).
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== forge-bench reliability =="
cargo test -p forge-bench --test reliability
if ($LASTEXITCODE -ne 0) { throw "reliability tests failed" }

Write-Host "== jobs unique / lease conformance =="
cargo test -p forge-jobs -- unique
if ($LASTEXITCODE -ne 0) { throw "forge-jobs unique tests failed" }

Write-Host "== auth session invalidation =="
cargo test -p forge-auth --test session_invalidation
if ($LASTEXITCODE -ne 0) { throw "session_invalidation failed" }

Write-Host "check-multi-instance OK"
