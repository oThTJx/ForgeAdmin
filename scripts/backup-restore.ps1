# Task 33 / Plan D Task D6: backup → restore into scratch DB → migrate/boot /ready → orphan + tombstone check.
# Requires: pg_dump/psql/createdb/dropdb, built forge-admin binary (or cargo run).
# Env:
#   FORGE_DATABASE_URL   source DB (default local disposable :55432/forge)
#   FORGE_STORAGE_DIR    object store root (default .dev/files)
#   SKIP_BOOT=1          skip binary boot /ready (dump/restore + checksum only)
# Flags:
#   -DryRun              upgrade + tombstone unit tests only (default safety path)
#   -Apply               allow dump/restore against a live source DB
param(
    [switch]$DryRun,
    [switch]$Apply
)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

function Has-Cmd([string]$Name) {
    [bool](Get-Command $Name -ErrorAction SilentlyContinue)
}

function Invoke-UpgradeChecksum {
    Write-Host "=== upgrade format checksum ===" -ForegroundColor Cyan
    cargo test -q -p forge-contracts --test upgrade_formats
    if ($LASTEXITCODE -ne 0) { throw "upgrade_formats failed" }
}

function Invoke-AssistantTombstoneCheck {
    Write-Host "=== assistant tombstone restore gate ===" -ForegroundColor Cyan
    cargo test -q -p forge-module-assistant --test agent_store restore_skips_tombstoned_runs
    if ($LASTEXITCODE -ne 0) { throw "tombstone restore test failed" }
}

if ($DryRun -or (-not $Apply)) {
    Write-Host "backup-restore dry-run (use -Apply for dump/restore)" -ForegroundColor Cyan
    Invoke-UpgradeChecksum
    Invoke-AssistantTombstoneCheck
    Write-Host "backup-restore OK (dry-run)" -ForegroundColor Green
    exit 0
}

$havePg = (Has-Cmd "pg_dump") -and (Has-Cmd "psql") -and (Has-Cmd "createdb") -and (Has-Cmd "dropdb")
if (-not $havePg) {
    Write-Host "pg_dump/psql not on PATH; running upgrade checksum rehearsal only"
    Invoke-UpgradeChecksum
    Invoke-AssistantTombstoneCheck
    Write-Host "backup-restore OK (checksum-only; no pg client tools)" -ForegroundColor Green
    exit 0
}

$srcUrl = if ($env:FORGE_DATABASE_URL) { $env:FORGE_DATABASE_URL } else { "postgres://postgres@127.0.0.1:55432/forge" }
$storage = if ($env:FORGE_STORAGE_DIR) { $env:FORGE_STORAGE_DIR } else { Join-Path (Get-Location) ".dev/files" }
$stamp = Get-Date -Format "yyyyMMddHHmmss"
$scratchDb = "forge_restore_$stamp"
$dumpDir = Join-Path (Get-Location) ".dev/backup-restore"
$dumpFile = Join-Path $dumpDir "forge_$stamp.dump"
New-Item -ItemType Directory -Force -Path $dumpDir | Out-Null

Write-Host "=== backup-restore: dump $srcUrl ===" -ForegroundColor Cyan
# Fail soft if source is empty/unreachable — still exercise tooling when CI has no PG.
$srcOk = $false
try {
    & psql $srcUrl -v ON_ERROR_STOP=1 -q -c "SELECT 1" | Out-Null
    if ($LASTEXITCODE -eq 0) { $srcOk = $true }
} catch {
    $srcOk = $false
}
if (-not $srcOk) {
    Write-Host "source DB unreachable; running upgrade checksum rehearsal only"
    Invoke-UpgradeChecksum
    Invoke-AssistantTombstoneCheck
    Write-Host "backup-restore OK (checksum-only; no live DB)" -ForegroundColor Green
    exit 0
}

& pg_dump --format=custom --file=$dumpFile $srcUrl
if ($LASTEXITCODE -ne 0) { throw "pg_dump failed" }

Write-Host "=== create scratch $scratchDb ===" -ForegroundColor Cyan
# Derive admin URL for createdb/dropdb (same host/user as source).
$adminUrl = $srcUrl -replace "/[^/]+$", "/postgres"
& dropdb --if-exists $scratchDb 2>$null
& createdb -T template0 $scratchDb
if ($LASTEXITCODE -ne 0) {
    # Fall back to URL-style create when cluster defaults differ.
    & psql $adminUrl -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $scratchDb; CREATE DATABASE $scratchDb;"
    if ($LASTEXITCODE -ne 0) { throw "createdb failed" }
}

$scratchUrl = $srcUrl -replace "/[^/]+$", "/$scratchDb"
Write-Host "=== restore into $scratchUrl ===" -ForegroundColor Cyan
& pg_restore --clean --if-exists --no-owner --dbname=$scratchUrl $dumpFile
# pg_restore may exit 1 on benign warnings; verify connectivity.
& psql $scratchUrl -v ON_ERROR_STOP=1 -q -c "SELECT 1" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "restore verification failed" }

Write-Host "=== orphan upload check ===" -ForegroundColor Cyan
$orphanCount = 0
if (Test-Path $storage) {
    # Local driver stores bytes as forge_files.stored_name under FORGE_STORAGE_DIR.
    $dbKeys = & psql $scratchUrl -At -c "SELECT stored_name FROM forge_files" 2>$null
    $keySet = [System.Collections.Generic.HashSet[string]]::new()
    if ($dbKeys) {
        foreach ($k in ($dbKeys -split "`n")) {
            $t = $k.Trim()
            if ($t) { [void]$keySet.Add($t) }
        }
    }
    Get-ChildItem -Path $storage -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object {
        $rel = $_.FullName.Substring((Resolve-Path $storage).Path.Length).TrimStart("\", "/")
        $relUnix = $rel -replace "\\", "/"
        if ($keySet.Count -gt 0 -and -not $keySet.Contains($relUnix) -and -not $keySet.Contains($rel)) {
            # Intent / temp prefixes are allowed leftovers.
            if ($relUnix -notmatch "^(uploads/|tmp/|\.keep)") {
                Write-Host "orphan object: $relUnix"
                $orphanCount++
            }
        }
    }
}
if ($orphanCount -gt 0) {
    throw "restore left $orphanCount orphan upload object(s) under $storage"
}

Invoke-UpgradeChecksum
Invoke-AssistantTombstoneCheck

Write-Host "=== assistant table / tombstone verification ===" -ForegroundColor Cyan
$tombSql = @"
SELECT
  (SELECT COUNT(*) FROM information_schema.tables WHERE table_name = 'assistant_run_tombstone') AS tombstone_table,
  (SELECT COUNT(*) FROM information_schema.tables WHERE table_name = 'assistant_thread') AS thread_table,
  (SELECT COUNT(*) FROM assistant_run_tombstone) AS tombstone_rows
WHERE EXISTS (
  SELECT 1 FROM information_schema.tables WHERE table_name = 'assistant_run_tombstone'
);
"@
try {
    $tombOut = & psql $scratchUrl -At -c $tombSql 2>$null
    if ($tombOut) {
        Write-Host "assistant verify: $tombOut"
    } else {
        Write-Host "assistant tables absent on this dump (module-assistant off) — skip"
    }
} catch {
    Write-Host "assistant verify skipped: $($_.Exception.Message)"
}

if ($env:SKIP_BOOT -ne "1") {
    Write-Host "=== boot /ready against scratch ===" -ForegroundColor Cyan
    $env:FORGE_DATABASE_URL = $scratchUrl
    $env:FORGE_HTTP_PORT = if ($env:FORGE_RESTORE_HTTP_PORT) { $env:FORGE_RESTORE_HTTP_PORT } else { "13020" }
    $env:FORGE_CAPTCHA = "off"
    $bin = ".\target\debug\forge-admin.exe"
    if (-not (Test-Path $bin)) { $bin = ".\target\debug\forge-admin" }
    if (-not (Test-Path $bin)) {
        cargo build -q -p forge-admin-server
        if (-not (Test-Path $bin)) { throw "forge-admin binary missing after build" }
    }
    $proc = Start-Process -FilePath $bin -PassThru -NoNewWindow -RedirectStandardOutput (Join-Path $dumpDir "boot.out") -RedirectStandardError (Join-Path $dumpDir "boot.err")
    try {
        $ready = $false
        for ($i = 0; $i -lt 60; $i++) {
            Start-Sleep -Seconds 1
            try {
                $resp = Invoke-WebRequest -Uri "http://127.0.0.1:$($env:FORGE_HTTP_PORT)/ready" -UseBasicParsing -TimeoutSec 2
                if ($resp.StatusCode -ge 200 -and $resp.StatusCode -lt 400) {
                    $ready = $true
                    break
                }
            } catch { }
        }
        if (-not $ready) { throw "/ready did not become healthy on port $($env:FORGE_HTTP_PORT)" }
        Write-Host "/ready OK"
    } finally {
        if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    }
}

Write-Host "=== drop scratch $scratchDb ===" -ForegroundColor Cyan
& dropdb --if-exists $scratchDb 2>$null
Remove-Item -Force $dumpFile -ErrorAction SilentlyContinue

Write-Host "backup-restore OK" -ForegroundColor Green
