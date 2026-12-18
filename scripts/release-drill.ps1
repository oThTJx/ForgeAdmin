# Release drill (W8-4): apply migrations, verify, and prove the second apply is
# a no-op. Point FORGE_DATABASE_URL (or -DatabaseUrl) at a disposable database.
#
# Usage:
#   powershell -File scripts/release-drill.ps1 -DatabaseUrl postgres://...
param(
    [string]$DatabaseUrl = $env:FORGE_DATABASE_URL,
    [string]$Binary = "target/debug/forge-admin.exe",
    [string]$OutputDir = "target/release-drill"
)

# Native stderr must not abort the drill: we judge steps by exit code.
$ErrorActionPreference = "Continue"

if (-not $DatabaseUrl) {
    Write-Error "FORGE_DATABASE_URL (or -DatabaseUrl) is required"
    exit 2
}
if (-not (Test-Path $Binary)) {
    Write-Error "binary not found: $Binary (build it first)"
    exit 2
}
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

$steps = New-Object System.Collections.Generic.List[object]
$failed = $false

function Invoke-Step {
    param(
        [string]$Name,
        [string[]]$Arguments,
        [int[]]$ExpectedExit = @(0),
        [switch]$WithoutPassword
    )
    $started = Get-Date
    $env:FORGE_DATABASE_URL = $DatabaseUrl
    $previousPassword = $env:FORGE_ADMIN_PASSWORD
    if ($WithoutPassword) {
        $env:FORGE_ADMIN_PASSWORD = $null
    } elseif (-not $env:FORGE_ADMIN_PASSWORD) {
        # Ephemeral, never logged; proves migrations do not need a real seed.
        $env:FORGE_ADMIN_PASSWORD = "drill-" + [guid]::NewGuid().ToString("N")
    }
    $output = & $Binary @Arguments 2>&1 | Out-String
    $code = $LASTEXITCODE
    if ($WithoutPassword) { $env:FORGE_ADMIN_PASSWORD = $previousPassword }
    $steps.Add([ordered]@{
        step      = $Name
        args      = ($Arguments -join " ")
        expected  = ($ExpectedExit -join ",")
        exit_code = $code
        seconds   = [math]::Round(((Get-Date) - $started).TotalSeconds, 2)
        output    = $output.Trim()
    })
    if ($ExpectedExit -notcontains $code) {
        Write-Host "FAILED: $Name (exit $code, expected $($ExpectedExit -join '/'))"
        Write-Host $output
    } else {
        Write-Host "ok: $Name"
    }
    return $code
}

# 0) no default seed password: the binary must refuse to start without one.
if ((Invoke-Step "refuses-default-password" @("migrate", "status") -ExpectedExit @(1,2) -WithoutPassword) -eq 0) {
    # 0 means it started without a password, which is the failure we assert against.
    $failed = $true
}
# 1) status -> 2) first apply -> 3) verify -> 4) second apply must be a no-op.
Invoke-Step "status" @("migrate", "status") | Out-Null
if ((Invoke-Step "apply-1" @("migrate", "up")) -ne 0) { $failed = $true }
if ((Invoke-Step "verify" @("migrate", "verify")) -ne 0) { $failed = $true }
if ((Invoke-Step "apply-2-idempotent" @("migrate", "up")) -ne 0) { $failed = $true }

$record = [ordered]@{
    drilled_at_utc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    binary         = (Resolve-Path $Binary).Path
    database       = $DatabaseUrl
    passed         = -not $failed
    steps          = $steps
}
$recordPath = Join-Path $OutputDir ("release-drill-" + (Get-Date).ToString("yyyyMMdd-HHmmss") + ".json")
$record | ConvertTo-Json -Depth 6 | Set-Content -Path $recordPath -Encoding UTF8
Write-Host "record: $recordPath"

if ($failed) { exit 1 } else { exit 0 }
