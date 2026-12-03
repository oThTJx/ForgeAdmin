# Start Forge Admin API + Ant Design Pro web in new PowerShell windows (Windows dev convenience).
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

Start-Process powershell -ArgumentList @(
  "-NoExit",
  "-Command",
  "Set-Location '$root'; pnpm --filter forge-admin-web dev"
)

Write-Host "Started API (:3020) and web (:5180). Login: admin / `$env:FORGE_ADMIN_PASSWORD, entry=admin."
