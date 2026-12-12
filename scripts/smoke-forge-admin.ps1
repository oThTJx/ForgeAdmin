# Smoke: login → menus → dashboard → users → roles → jobs → orders
$ErrorActionPreference = "Stop"
# Product requires Postgres. Default to the docker-compose database if unset.
if (-not $env:FORGE_DATABASE_URL) {
  $env:FORGE_DATABASE_URL = "postgres://postgres:postgres@127.0.0.1:5432/forge"
}
$base = if ($env:FORGE_ADMIN_URL) { $env:FORGE_ADMIN_URL.TrimEnd('/') } else { "http://127.0.0.1:3020" }

function Get-Json($method, $path, $token = $null, $body = $null, $extraHeaders = $null) {
  $headers = @{}
  if ($token) { $headers.Authorization = "Bearer $token" }
  if ($extraHeaders) { $extraHeaders.GetEnumerator() | ForEach-Object { $headers[$_.Key] = $_.Value } }
  $params = @{
    Uri             = "$base$path"
    Method          = $method
    Headers         = $headers
    ContentType     = "application/json"
    UseBasicParsing = $true
  }
  if ($null -ne $body) { $params.Body = ($body | ConvertTo-Json -Compress -Depth 8) }
  return Invoke-RestMethod @params
}

if (-not $env:FORGE_ADMIN_PASSWORD) { throw "Set FORGE_ADMIN_PASSWORD to the seeded admin password" }

Write-Host "smoke against $base"
$health = Get-Json GET "/health"
if (-not $health.ok) { throw "health failed" }

# Machine smoke cannot solve an image captcha; run the API with FORGE_CAPTCHA=off for CI.
$loginCfg = Get-Json GET "/auth/login-config"
if ($loginCfg.captcha_required) {
  throw "captcha enabled: restart API with FORGE_CAPTCHA=off to run the smoke test"
}

$login = Get-Json POST "/auth/login" $null @{
  username = "admin"
  password = $env:FORGE_ADMIN_PASSWORD
  entry    = "admin"
} @{ "X-Forge-Return-Token" = "true" }
if (-not $login.token) { throw "login missing token" }
$token = $login.token

$menus = Get-Json GET "/admin/menus/tree" $token
if ($menus.data.Count -lt 1) { throw "menus empty" }

$dash = Get-Json GET "/admin/dashboard" $token
if ($dash.data.users -lt 1) { throw "dashboard users < 1" }

$users = Get-Json GET "/admin/users" $token
if ($users.total -lt 1) { throw "users empty" }

$roles = Get-Json GET "/admin/roles" $token
if ($roles.total -lt 1) { throw "roles empty" }

$jobs = Get-Json GET "/admin/jobs" $token
$null = $jobs.data

$orders = Get-Json GET "/admin/orders?pagination[page]=1&pagination[pageSize]=10" $token
if ($orders.total -lt 1) { throw "orders empty" }

Write-Host "OK menus=$($menus.data.Count) users=$($users.total) roles=$($roles.total) orders=$($orders.total)"
