# Assert security-audit.ps1 fails closed when cargo deny/audit tools are missing.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$realCargo = (Get-Command cargo -ErrorAction Stop).Source
$stub = Join-Path ([System.IO.Path]::GetTempPath()) ("forge-sec-stub-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $stub | Out-Null
try {
    $cargoCmd = Join-Path $stub "cargo.cmd"
    @"
@echo off
if /I "%~1"=="deny" (
  echo stub cargo-deny: not installed 1>&2
  exit /b 127
)
if /I "%~1"=="audit" (
  echo stub cargo-audit: not installed 1>&2
  exit /b 127
)
"$realCargo" %*
"@ | Set-Content -Path $cargoCmd -Encoding ASCII

    $env:Path = "$stub;$env:Path"
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $out = & powershell -NoProfile -File scripts/security-audit.ps1 2>&1 | ForEach-Object { "$_" }
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
    }
    $text = $out -join "`n"
    if ($code -eq 0) {
        Write-Host $text
        throw "expected security-audit.ps1 to fail when cargo-deny/audit are missing"
    }
    if ($text -notmatch 'cargo-deny not installed|install with: cargo install cargo-deny') {
        Write-Host $text
        throw "expected an explicit cargo-deny hard-fail message"
    }
    Write-Host "security-audit.self-test OK (missing tools → exit $code)"
}
finally {
    Remove-Item -Recurse -Force $stub -ErrorAction SilentlyContinue
}
