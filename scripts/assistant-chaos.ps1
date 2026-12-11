# Assistant chaos harness (Plan D Task D3). Windows twin of assistant-chaos.sh.
# Full mode is a bounded scaffold: validates gates and prints the planned window;
# it does not inject provider faults or kill workers yet.
param(
    [switch]$DryRun,
    [ValidateSet("kill-worker", "provider-500", "provider-timeout", "approval-storm")]
    [string]$Mode = "provider-500",
    [ValidateSet("worker", "chaos", "assistant-chaos")]
    [string]$Profile = "worker"
)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "== assistant-chaos plan =="
Write-Host "mode=$Mode profile=$Profile"

if ($DryRun) {
    Write-Host "assistant-chaos dry-run OK (no process killed; no DB touched; no faults injected)"
    exit 0
}

if ($env:FORGE_CHAOS_ALLOW -ne "1") {
    throw "refusing chaos run: set FORGE_CHAOS_ALLOW=1 and target a dedicated profile/DB"
}

Write-Host "chaos window planned mode=$Mode profile=$Profile"
Write-Host "scaffold: no faults injected; no PIDs killed; no DB mutated"
Write-Host "recovery series to watch when injection lands: forge_assistant_recovery_total"
Write-Host "assistant-chaos scaffold OK (gates only; fault injection not implemented)"
