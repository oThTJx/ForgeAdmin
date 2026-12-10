# Single-product frontend layout gate for apps/forge-admin/web.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

$violations = New-Object System.Collections.Generic.List[string]
function Has-TrackedContent([string]$path) {
  return @(git ls-files -- $path).Count -gt 0
}

if ((Test-Path "packages") -and (Has-TrackedContent "packages")) {
  $violations.Add("tracked root packages/ must not exist; Admin frontend lives under apps/forge-admin/web")
}

foreach ($legacy in @("web-shadcn", "web-vben", "web-soybean", "web-tailadmin")) {
  if ((Test-Path "apps/forge-admin/$legacy") -and (Has-TrackedContent "apps/forge-admin/$legacy")) {
    $violations.Add("tracked legacy multi-shell path must not exist: apps/forge-admin/$legacy")
  }
}

$dir = "apps/forge-admin/web"
if (-not (Test-Path "$dir/package.json")) { $violations.Add("web missing package.json") }
if (-not (Test-Path "$dir/src/runtime/manifest.ts")) { $violations.Add("web missing src/runtime/manifest.ts") }
if (-not (Test-Path "$dir/src/spec/index.ts")) { $violations.Add("web missing src/spec (admin contract layer)") }
if (-not (Test-Path "$dir/src/core/index.ts")) { $violations.Add("web missing src/core (core layer barrel)") }
if (Test-Path "$dir/src/admin-core") { $violations.Add("web still has legacy src/admin-core") }
if (Test-Path "$dir/src/admin-vue") { $violations.Add("web still has legacy src/admin-vue") }

$pkgText = if (Test-Path "$dir/package.json") { Get-Content "$dir/package.json" -Raw } else { "" }
if ($pkgText -match '"@forge/admin-(spec|core|react|vue)"') {
  $violations.Add("web package.json must not depend on @forge/admin-* workspace packages")
}

if (Test-Path "$dir/src") {
  $hits = Get-ChildItem "$dir/src" -Recurse -Include *.ts,*.tsx,*.vue -ErrorAction SilentlyContinue |
    Select-String -Pattern 'from ["'']@forge/admin-|from ["'']@admin-core["'']|src/admin-core|src/admin-vue' |
    Select-Object -First 5
  if ($hits) {
    $violations.Add("web src still imports @forge/admin-* or legacy admin-core/admin-vue")
  }
}

if ($violations.Count -gt 0) {
  Write-Host "FRONTEND ISOLATION violations:" -ForegroundColor Red
  $violations | ForEach-Object { Write-Host "  $_" }
  exit 1
}

Write-Host "FRONTEND ISOLATION OK."
