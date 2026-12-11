# Assistant load harness (Plan D Task D3). Windows twin of load-assistant.sh.
param(
    [switch]$DryRun,
    [switch]$Pg,
    [int]$Conversations = $(if ($env:FORGE_LOAD_CONVERSATIONS) { [int]$env:FORGE_LOAD_CONVERSATIONS } else { 4 }),
    [int]$Turns = $(if ($env:FORGE_LOAD_TURNS) { [int]$env:FORGE_LOAD_TURNS } else { 5 })
)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== forge-bench assistant_turn compile =="
cargo bench -p forge-bench --bench assistant_turn --no-run
if ($LASTEXITCODE -ne 0) { throw "cargo bench --no-run failed" }

if ($DryRun) {
    Write-Host "load-assistant dry-run OK (conversations=$Conversations turns=$Turns pg=$Pg)"
    if ($Pg) {
        Write-Host "note: -Pg is reserved; dry-run does not open Postgres"
    }
    exit 0
}

if ($env:FORGE_LOAD_ALLOW -ne "1") {
    throw "refusing full load run: set FORGE_LOAD_ALLOW=1 (use -DryRun to compile only)"
}

if ($Pg) {
    if (-not $env:FORGE_DATABASE_URL) {
        throw "refusing -Pg without FORGE_DATABASE_URL"
    }
    throw "refusing -Pg: Postgres-backed load path is not wired yet (bench remains in-memory). Omit -Pg for the memory bench, or use -DryRun."
}

Write-Host "== assistant_turn bench =="
cargo bench -p forge-bench --bench assistant_turn -- --quick
if ($LASTEXITCODE -ne 0) { throw "assistant_turn bench failed" }
Write-Host "{`"conversations`":$Conversations,`"turns_each`":$Turns,`"pg`":false,`"store`":`"memory`",`"status`":`"bench_completed`"}"
Write-Host "load-assistant OK"
