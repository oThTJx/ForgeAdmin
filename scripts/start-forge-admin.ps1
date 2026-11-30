# Start Forge Admin API + Web (two windows on Windows).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

Start-Process powershell -ArgumentList @(
  "-NoExit",
  "-Command",
  "Set-Location '$root'; cargo run -p forge-admin-server"
)

Start-Process powershell -ArgumentList @(
  "-NoExit",
  "-Command",
  "Set-Location '$root\apps\forge-admin\web'; if (-not (Test-Path node_modules)) { npm install }; npm run dev"
)

Write-Host "Started API (:3020) and Web (:5180) in new windows."
Write-Host "Login: admin / admin123  entry=admin"
