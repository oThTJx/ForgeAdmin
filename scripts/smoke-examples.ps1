# Compile/run capability examples + profile smoke (ADR-021).
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== examples compile =="
cargo build -q -p minimal-kernel -p agent-cli -p jobs-cli -p forge-api -p admin-agent -p forge-api-minimal -p forge-worker
if ($LASTEXITCODE -ne 0) { throw "example/profile build failed" }

Write-Host "== upgrade fixtures =="
cargo test -q -p forge-contracts --test upgrade_formats
if ($LASTEXITCODE -ne 0) { throw "upgrade_formats failed" }

Write-Host "== profile: api-minimal =="
cargo check -p forge-api-minimal -q
if ($LASTEXITCODE -ne 0) { throw "api-minimal check failed" }
$tree = cargo tree -p forge-api-minimal 2>&1 | Out-String
foreach ($banned in @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-workflow")) {
    if ($tree -match [regex]::Escape($banned)) {
        throw "api-minimal must not depend on $banned"
    }
}
$out = cargo run -q -p forge-api-minimal 2>&1 | Out-String
if ($out -notmatch "api-minimal ready") { throw "api-minimal smoke failed" }

Write-Host "== profile: worker =="
cargo check -p forge-worker -q
if ($LASTEXITCODE -ne 0) { throw "worker check failed" }
$src = Get-Content -Raw apps/worker/src/main.rs
if ($src -match 'TcpListener|axum::Server|hyper::Server|\.listen\(|HttpServer') {
    throw "worker must not start an HTTP server"
}
$out = cargo run -q -p forge-worker 2>&1 | Out-String
if ($out -notmatch "worker handled") { throw "worker output missing handled job" }

Write-Host "== example binaries smoke =="
$out = cargo run -q -p minimal-kernel 2>&1 | Out-String
if ($out -notmatch "running app=") { throw "minimal-kernel smoke failed" }
$out = cargo run -q -p admin-agent 2>&1 | Out-String
if ($out -notmatch "notes=") { throw "admin-agent smoke failed" }

Write-Host "smoke-examples OK"
