# Start Forge Admin API + Web (two windows on Windows).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

# Product requires Postgres. Start it with `docker compose up -d` first.
if (-not $env:FORGE_DATABASE_URL) {
  $env:FORGE_DATABASE_URL = "postgres://postgres:postgres@127.0.0.1:5432/forge"
}
Write-Host "Using FORGE_DATABASE_URL=$env:FORGE_DATABASE_URL (run 'docker compose up -d' if not started)."

Start-Process powershell -ArgumentList @(
  "-NoExit",
  "-Command",
  "Set-Location '$root'; `$env:FORGE_DATABASE_URL='$env:FORGE_DATABASE_URL'; cargo run -p forge-admin-server"
)

Start-Process powershell -ArgumentList @(
  "-NoExit",
  "-Command",
  "Set-Location '$root\apps\forge-admin\web'; if (-not (Test-Path node_modules)) { npm install }; npm run dev"
)

Write-Host "Started API (:3020) and Web (:5180) in new windows."
Write-Host "Login: admin / admin123  entry=admin"
