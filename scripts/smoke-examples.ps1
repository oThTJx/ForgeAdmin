# Compile/run capability examples + template smoke (Plan 06 Task 6).
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== examples compile =="
cargo build -q -p minimal-kernel -p agent-cli -p jobs-cli -p forge-api -p admin-agent -p remote-extension-example
if ($LASTEXITCODE -ne 0) { throw "example build failed" }

Write-Host "== upgrade fixtures =="
cargo test -q -p forge-contracts --test upgrade_formats
if ($LASTEXITCODE -ne 0) { throw "upgrade_formats failed" }
cargo test -q -p forge-extension-api --test upgrade_manifest
if ($LASTEXITCODE -ne 0) { throw "upgrade_manifest failed" }

Write-Host "== template: minimal-api =="
cargo check --manifest-path templates/minimal-api/Cargo.toml -q
if ($LASTEXITCODE -ne 0) { throw "minimal-api check failed" }
$tree = cargo tree --manifest-path templates/minimal-api/Cargo.toml 2>&1 | Out-String
foreach ($banned in @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-workflow")) {
    if ($tree -match [regex]::Escape($banned)) {
        throw "minimal-api must not depend on $banned"
    }
}

Write-Host "== template: admin-app =="
cargo check --manifest-path templates/admin-app/Cargo.toml -q
if ($LASTEXITCODE -ne 0) { throw "admin-app check failed" }

Write-Host "== template: worker-service =="
cargo check --manifest-path templates/worker-service/Cargo.toml -q
if ($LASTEXITCODE -ne 0) { throw "worker-service check failed" }
$src = Get-Content -Raw templates/worker-service/src/main.rs
if ($src -match 'TcpListener|axum::Server|hyper::Server|\.listen\(|HttpServer') {
    throw "worker-service must not start an HTTP server"
}
$out = cargo run --manifest-path templates/worker-service/Cargo.toml -q 2>&1 | Out-String
if ($out -notmatch "worker claimed") { throw "worker-service output missing claim" }

Write-Host "== example binaries smoke =="
$out = cargo run -q -p minimal-kernel 2>&1 | Out-String
if ($out -notmatch "running app=") { throw "minimal-kernel smoke failed" }
$out = cargo run -q -p admin-agent 2>&1 | Out-String
if ($out -notmatch "notes=") { throw "admin-agent smoke failed" }
$out = cargo run -q -p remote-extension-example 2>&1 | Out-String
if ($out -notmatch "remote extension") { throw "remote-extension smoke failed" }

Write-Host "smoke-examples OK"
