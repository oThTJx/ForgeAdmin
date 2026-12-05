# Visual + interaction smoke for the product web. Requires dev-admin-stack (API + SPA).
# UI_EDGE: path to Chrome/Edge. SMOKE=1 (default) screenshots; CRUD=1 also mutates test rows.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

function Test-HttpOk([string]$url) {
    try {
        $resp = Invoke-WebRequest -Uri $url -UseBasicParsing -TimeoutSec 5
        return $resp.StatusCode -ge 200 -and $resp.StatusCode -lt 400
    } catch {
        return $false
    }
}

function Reset-CrudData {
    $dbUrl = if ($env:FORGE_DATABASE_URL) { $env:FORGE_DATABASE_URL } else { "postgres://postgres@127.0.0.1:55432/forge" }
    $psql = if ($env:PSQL_BIN) { $env:PSQL_BIN } else { "psql" }
    if (-not (Get-Command $psql -ErrorAction SilentlyContinue)) { return }
    & $psql $dbUrl -v ON_ERROR_STOP=1 -q -c @"
UPDATE orders SET deleted=false WHERE id='o1';
UPDATE forge_roles SET menu_ids='[]'::jsonb WHERE id='role-admin';
DELETE FROM forge_user_extras WHERE user_id IN (SELECT id FROM forge_users WHERE username LIKE 'uitest%');
DELETE FROM forge_users WHERE username LIKE 'uitest%';
"@ | Out-Null
}

if (-not (Test-HttpOk "http://127.0.0.1:3020/health")) {
    Write-Error "API :3020 is not responding; run scripts/dev-admin-stack.sh first"
}
if (-not (Test-HttpOk "http://127.0.0.1:5180/")) {
    Write-Error "frontend :5180 is not responding; run scripts/dev-admin-stack.sh first"
}

Write-Host "== web visual smoke =="
Push-Location "apps/forge-admin/web"
try {
    node scripts/ui-check.mjs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if ($env:CRUD -eq "1") {
        Reset-CrudData
        Write-Host "== web CRUD smoke =="
        node scripts/ui-crud-check.mjs
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
} finally {
    Pop-Location
}

Write-Host "e2e-admin OK"
