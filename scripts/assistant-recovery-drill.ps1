# Assistant recovery drill (Plan D Task D4). Windows twin of assistant-recovery-drill.sh.
param(
    [switch]$DryRun
)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== assistant recovery test =="
cargo test -p forge-module-assistant --test recovery recovery_resumes_after_owner_drop -- --nocapture
if ($LASTEXITCODE -ne 0) { throw "recovery test failed" }

if ($DryRun) {
    Write-Host "assistant-recovery-drill dry-run OK (memory owner-drop proof)"
    exit 0
}

if (-not $env:FORGE_DATABASE_URL) {
    Write-Host "no FORGE_DATABASE_URL; skipping process-level PG drill (memory proof already ran)"
    Write-Host "assistant-recovery-drill OK"
    exit 0
}

Write-Host "== PG-backed recovery path available =="
cargo test -p forge-module-assistant --test recovery -- --nocapture
if ($LASTEXITCODE -ne 0) { throw "recovery suite failed" }
Write-Host "assistant-recovery-drill OK"
