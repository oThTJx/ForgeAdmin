# Compile/run capability examples + profile smoke (ADR-021).
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== examples compile =="
cargo build -q -p minimal-kernel -p agent-cli -p jobs-cli -p forge-api -p admin-agent -p forge-admin-server
if ($LASTEXITCODE -ne 0) { throw "example/profile build failed" }

Write-Host "== upgrade fixtures =="
cargo test -q -p forge-contracts --test upgrade_formats
if ($LASTEXITCODE -ne 0) { throw "upgrade_formats failed" }

Write-Host "== profile: api-minimal (check-profile) =="
$out = cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/api-minimal/profile.toml --check-profile 2>&1 | Out-String
if ($LASTEXITCODE -ne 0) { throw "api-minimal check-profile failed: $out" }
if ($out -notmatch "forge.module.health") { throw "api-minimal dump missing health module" }
if ($out -match "forge.module.system") { throw "api-minimal must not enable system" }

Write-Host "== profile: worker (check-profile) =="
$out = cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/worker/profile.toml --role worker --check-profile 2>&1 | Out-String
if ($LASTEXITCODE -ne 0) { throw "worker check-profile failed: $out" }
if ($out -notmatch "forge.module.worker") { throw "worker dump missing worker module" }
if ($out -match "forge.module.system") { throw "worker must not enable system" }

Write-Host "== example binaries smoke =="
$out = cargo run -q -p minimal-kernel 2>&1 | Out-String
if ($out -notmatch "running app=") { throw "minimal-kernel smoke failed" }
$out = cargo run -q -p admin-agent 2>&1 | Out-String
if ($out -notmatch "notes=") { throw "admin-agent smoke failed" }

Write-Host "smoke-examples OK"
