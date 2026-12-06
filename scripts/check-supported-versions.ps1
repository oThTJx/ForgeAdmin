# Assert supported-version pins stay aligned (Plan 06 Task 7).
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$doc = "docs/SUPPORTED-VERSIONS.md"
if (-not (Test-Path $doc)) { throw "missing $doc" }
if (-not (Test-Path docs/RELEASE.md)) { throw "missing docs/RELEASE.md" }

Write-Host "== rust-version =="
$cargo = Get-Content -Raw Cargo.toml
if ($cargo -notmatch 'rust-version\s*=\s*"([^"]+)"') { throw "rust-version missing" }
$msrv = $Matches[1]
$docText = Get-Content -Raw $doc
if ($docText -notmatch [regex]::Escape($msrv)) { throw "SUPPORTED-VERSIONS missing rust $msrv" }
if (Get-Command rustc -ErrorAction SilentlyContinue) {
    Write-Host ("rustc={0} msrv={1}" -f (rustc -V), $msrv)
}

Write-Host "== packageManager / node engines =="
$pkg = Get-Content -Raw package.json
if ($pkg -notmatch 'pnpm@11\.22\.0') { throw "packageManager pin drift" }
if ($pkg -notmatch '"engines"') { throw "package.json engines missing" }
if ($pkg -notmatch '"node"') { throw "package.json node engine missing" }
if ($docText -notmatch "11\.22\.0") { throw "SUPPORTED-VERSIONS missing pnpm pin" }

Write-Host "== postgres / redis images =="
$compose = Get-Content -Raw deploy/compose.yml
if ($compose -notmatch 'image:\s*postgres:16') { throw "compose postgres pin drift" }
if ($compose -notmatch 'image:\s*redis:7') { throw "compose redis pin drift" }

Write-Host "== CI matrix pins =="
$ci = Get-Content -Raw .github/workflows/ci.yml
if ($ci -notmatch 'postgres:16') { throw "ci.yml missing postgres:16" }
if ($ci -notmatch '11\.22\.0') { throw "ci.yml missing pnpm pin" }
if ($ci -notmatch 'node-version') { throw "ci.yml missing node-version" }
if ($ci -notmatch '1\.88') { throw "ci.yml missing MSRV 1.88 job/pin" }

Write-Host "== platform contract versions documented =="
if ($docText -notmatch 'Admin spec') { throw "doc missing Admin spec" }
if ($docText -notmatch 'Agent run format') { throw "doc missing Agent run format" }
if ($docText -notmatch 'forge-compose|ADR-021|Module / Bundle / Profile') {
    throw "doc missing Module/Bundle/Profile composition note"
}

Write-Host "check-supported-versions OK"
