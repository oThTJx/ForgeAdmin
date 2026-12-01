# Start Forge Admin API + SPAs in new PowerShell windows (Windows dev convenience).
# Default: Ant Design Pro (:5180). Use -AllFrontends for :5180-:5184.
param([switch]$AllFrontends)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

if (-not $env:FORGE_DATABASE_URL) {
  $env:FORGE_DATABASE_URL = "postgres://postgres:postgres@127.0.0.1:5432/forge"
}
if (-not $env:FORGE_ADMIN_PASSWORD) {
  Write-Warning "FORGE_ADMIN_PASSWORD is unset; the API refuses weak/missing seed passwords. Set it before running."
}
Write-Host "Using FORGE_DATABASE_URL=$env:FORGE_DATABASE_URL (run 'docker compose up -d postgres' if not started)."

if (-not (Test-Path "$root\node_modules")) {
  Write-Host "Installing workspace dependencies (pnpm install)..."
  Push-Location $root
  pnpm install
  Pop-Location
}

Start-Process powershell -ArgumentList @(
  "-NoExit",
  "-Command",
  "Set-Location '$root'; `$env:FORGE_DATABASE_URL='$env:FORGE_DATABASE_URL'; `$env:FORGE_ADMIN_PASSWORD='$env:FORGE_ADMIN_PASSWORD'; cargo run -p forge-admin-server"
)

$frontends = @(
  @{ Name = "forge-admin-web"; Dir = "web"; Port = 5180 }
)
if ($AllFrontends) {
  $frontends += @(
    @{ Name = "forge-admin-web-shadcn"; Dir = "web-shadcn"; Port = 5181 },
    @{ Name = "forge-admin-web-vben"; Dir = "web-vben"; Port = 5182 },
    @{ Name = "forge-admin-web-soybean"; Dir = "web-soybean"; Port = 5183 },
    @{ Name = "forge-admin-web-tailadmin"; Dir = "web-tailadmin"; Port = 5184 }
  )
}

foreach ($app in $frontends) {
  Start-Process powershell -ArgumentList @(
    "-NoExit",
    "-Command",
    "Set-Location '$root'; pnpm --filter $($app.Name) dev"
  )
  Write-Host "Started $($app.Name) on :$($app.Port)"
}

Write-Host "Started API (:3020). Login: admin / `$env:FORGE_ADMIN_PASSWORD, entry=admin."
