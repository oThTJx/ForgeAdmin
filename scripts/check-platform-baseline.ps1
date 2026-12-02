# Verify the platform refactor baseline document exists and has required sections.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$baseline = "docs/superpowers/baselines/2026-12-01-platform-baseline.md"
if (-not (Test-Path $baseline)) {
    throw "FAIL: missing baseline document: $baseline"
}

$text = Get-Content -Raw $baseline
$missing = $false
foreach ($heading in @("Rust", "Frontend", "Security Baseline")) {
    if ($text -notmatch "(?m)^#+\s*$([regex]::Escape($heading))(\s|$)") {
        Write-Host "FAIL: baseline missing required heading: $heading"
        $missing = $true
    }
}
if ($missing) { throw "check-platform-baseline failed" }

Write-Host "OK: platform baseline present ($baseline)"
