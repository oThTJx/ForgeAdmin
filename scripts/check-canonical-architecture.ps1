# Canonical architecture invariant gate (Plan 06 Task 9).
# Fails on superseded plugin bags, local Admin SDK duplicates, and layout violations.
# Immutable migration ledger SQL/fixtures that still name historical plugin_*
# columns are excluded (data-transition artifacts only).
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$violations = New-Object System.Collections.Generic.List[string]

function Add-Violation([string]$msg) {
    $violations.Add($msg) | Out-Null
}

foreach ($p in @("crates/plugins", "apps/forge-admin/plugins", "plugins")) {
    if (Test-Path $p) {
        Add-Violation "forbidden path exists: $p"
    }
}

$shellRoots = Get-ChildItem "apps/forge-admin" -Directory -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -like "web*" }
foreach ($shell in $shellRoots) {
    foreach ($dup in @("src/admin-core", "src/admin-vue")) {
        $path = Join-Path $shell.FullName $dup
        if (Test-Path $path) {
            Add-Violation "local Admin SDK duplicate: apps/forge-admin/$($shell.Name)/$dup"
        }
    }
}

foreach ($cap in @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-crm")) {
    $hits = @(Get-ChildItem "crates/modules" -Recurse -Directory -Filter $cap -ErrorAction SilentlyContinue)
    if ($hits.Count -ne 1) {
        Add-Violation "expected exactly one crates/modules/**/$cap, found $($hits.Count)"
        continue
    }
    $toml = Join-Path $hits[0].FullName "Cargo.toml"
    if (-not (Test-Path $toml)) {
        Add-Violation "missing Cargo.toml for $cap"
        continue
    }
    $raw = Get-Content -Raw $toml
    if ($raw -match 'forge-extension-api|forge-extension-host|forge-extension-remote') {
        Add-Violation "$cap must not depend on deleted extension infrastructure"
    }
}

foreach ($p in @(
        "crates/capabilities",
        "crates/extensions",
        "apps/forge-admin/extensions",
        "crates/testing/forge-extension-testkit"
    )) {
    if (Test-Path $p) {
        Add-Violation "forbidden legacy path exists: $p"
    }
}

# Superseded type / bag / module-id patterns (not historical SQL column names).
$banned = @(
    "AdminContributionBag",
    "AdminPluginBag",
    "PluginManifest",
    "PluginModule",
    "PluginCapability",
    "PluginPreflight",
    "PluginBuilder",
    "SystemPlugin",
    "TaskPlugin",
    "StoragePlugin",
    "forge.plugin.",
    "MemoryPluginMigrationLedger",
    "PgPluginMigrationStore",
    "forge_plugin_migrations",
    "forge_migrations",
    "validate_plugin",
    "ResourceDefinition::new"
)

$scanRoots = @("apps", "crates")
$excludeDir = '\\(target|node_modules|\.git|dist|archive|migrations|fixtures)\\'
# Cutover SQL + migration adapters may still mention legacy ledger names as
# one-time data-transition sources; production call sites must not.
$excludeFile = '(check-canonical-architecture\.(ps1|sh)|migration\.rs|migrations\.rs|pg_migration|migrate)'

$hits = Get-ChildItem -Path $scanRoots -Recurse -File -ErrorAction SilentlyContinue |
    Where-Object {
        $_.FullName -notmatch $excludeDir -and
        $_.Name -notmatch $excludeFile -and
        $_.Extension -match '\.(rs|ts|tsx|vue|js|mjs|toml)$'
    }

foreach ($pattern in $banned) {
    $found = $hits | Select-String -Pattern ([regex]::Escape($pattern)) -SimpleMatch -ErrorAction SilentlyContinue
    foreach ($f in @($found)) {
        $rel = $f.Path.Substring((Get-Location).Path.Length + 1)
        Add-Violation ("banned symbol `{0}` in {1}:{2}" -f $pattern, $rel, $f.LineNumber)
    }
}

# Cross-shell isolation is enforced by check-frontend-isolation (invoked from e2e).
if (Test-Path "scripts/check-frontend-isolation.ps1") {
    & powershell -NoProfile -File scripts/check-frontend-isolation.ps1
    if ($LASTEXITCODE -ne 0) {
        Add-Violation "frontend isolation check failed"
    }
}

# Layer dependency fixtures (Plan 1 Task 2): every illegal edge must be rejected.
if (Test-Path "scripts/check-dep-edges.ps1") {
    & powershell -NoProfile -File scripts/check-dep-edges.ps1 -FixturesOnly
    if ($LASTEXITCODE -ne 0) {
        Add-Violation "architecture-layers fixture self-test failed"
    }
}

if ($violations.Count -gt 0) {
    Write-Host "canonical architecture violations:"
    $unique = $violations | Select-Object -Unique
    $unique | ForEach-Object { Write-Host " - $_" }
    throw ("check-canonical-architecture failed with {0} finding(s)" -f @($unique).Count)
}

Write-Host "check-canonical-architecture OK"
