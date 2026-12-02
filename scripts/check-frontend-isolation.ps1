# Shells build independently against shared Admin SDK packages under packages/.
# Cross-app imports and local admin-core/admin-vue duplicates are forbidden.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)
if (-not (Test-Path "apps/forge-admin")) {
  Set-Location (Split-Path -Parent $PSScriptRoot)
}

$violations = New-Object System.Collections.Generic.List[string]

$allowed = @(
  "packages/admin-spec",
  "packages/admin-core",
  "packages/admin-react",
  "packages/admin-vue"
)
if (Test-Path "packages") {
  Get-ChildItem "packages" -Directory | ForEach-Object {
    $pkg = "packages/$($_.Name)"
    if ($allowed -notcontains $pkg) {
      $violations.Add("unexpected package path: $pkg (only Admin SDK packages are allowed)")
    }
  }
}

function Test-Shell([string]$App, [string]$Stack) {
  $dir = "apps/forge-admin/$App"
  if (-not (Test-Path "$dir/package.json")) { $violations.Add("$App missing package.json") }
  if (-not (Test-Path "$dir/src/shell/manifest.ts")) { $violations.Add("$App missing src/shell/manifest.ts") }
  if (Test-Path "$dir/src/admin-core") {
    $violations.Add("$App still has local src/admin-core (must use @forge/admin-core)")
  }
  if (Test-Path "$dir/src/admin-vue") {
    $violations.Add("$App still has local src/admin-vue (must use @forge/admin-vue)")
  }
  $pkgText = if (Test-Path "$dir/package.json") { Get-Content "$dir/package.json" -Raw } else { "" }
  if ($pkgText -notmatch '"@forge/admin-core"') { $violations.Add("$App package.json missing @forge/admin-core") }
  if ($pkgText -notmatch '"@forge/admin-spec"') { $violations.Add("$App package.json missing @forge/admin-spec") }
  if ($Stack -eq "react") {
    if ($pkgText -notmatch '"@forge/admin-react"') { $violations.Add("$App package.json missing @forge/admin-react") }
  } else {
    if ($pkgText -notmatch '"@forge/admin-vue"') { $violations.Add("$App package.json missing @forge/admin-vue") }
  }
  if (Test-Path "$dir/src") {
    $hits = Get-ChildItem "$dir/src" -Recurse -Include *.ts,*.tsx,*.vue -ErrorAction SilentlyContinue |
      Select-String -Pattern 'from ["''][^"'']*apps/forge-admin/web|from ["'']\.\./web-|from ["'']@admin-core["'']|src/admin-core|src/admin-vue' |
      Select-Object -First 5
    if ($hits) {
      $violations.Add("$App src appears to import another shell or local admin-core/admin-vue")
    }
  }
}

Test-Shell web react
Test-Shell web-shadcn react
Test-Shell web-tailadmin react
Test-Shell web-vben vue
Test-Shell web-soybean vue

if ($violations.Count -gt 0) {
  Write-Host "FRONTEND ISOLATION violations:" -ForegroundColor Red
  $violations | ForEach-Object { Write-Host "  $_" }
  exit 1
}

Write-Host "FRONTEND ISOLATION OK."
