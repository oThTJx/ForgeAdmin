# End-to-end foundation acceptance runner (ADR-021).
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

function Invoke-Step([string]$name, [scriptblock]$block) {
    Write-Host "== $name =="
    & $block
    if ($LASTEXITCODE -ne 0 -and $null -ne $LASTEXITCODE) {
        throw "step failed: $name (exit $LASTEXITCODE)"
    }
}

Invoke-Step "canonical architecture" {
    powershell -NoProfile -File scripts/check-canonical-architecture.ps1
}
Invoke-Step "supported versions" {
    powershell -NoProfile -File scripts/check-supported-versions.ps1
}
Invoke-Step "security audit" {
    powershell -NoProfile -File scripts/security-audit.ps1
}
Invoke-Step "examples + profiles" {
    powershell -NoProfile -File scripts/smoke-examples.ps1
}
Invoke-Step "admin platform smoke" {
    powershell -NoProfile -File scripts/smoke-admin-platform.ps1
}
Invoke-Step "multi-instance reliability" {
    powershell -NoProfile -File scripts/check-multi-instance.ps1
}
Invoke-Step "storage contracts" {
    cargo test -q -p forge-storage --test object
    cargo test -q -p forge-storage-s3 --test s3
}
Invoke-Step "compose" {
    cargo test -q -p forge-compose
}
Invoke-Step "agent/jobs/obs conformance" {
    cargo test -q -p forge-conformance --test jobs --test agent --test observability
}
Invoke-Step "forge-bench reliability" {
    cargo test -q -p forge-bench --test reliability
}
Invoke-Step "upgrade fixtures" {
    cargo test -q -p forge-contracts --test upgrade_formats
}

Write-Host "e2e-platform-foundation OK"
