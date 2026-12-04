# Compare forge-admin --list-modules output against expected ids per feature set.
$ErrorActionPreference = "Stop"

function Get-ModuleList([string[]]$CargoArgs) {
    # Cargo writes warnings to stderr; do not treat ErrorRecords as terminating.
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $raw = & cargo run -q -p forge-admin-server --bin forge-admin @CargoArgs -- --list-modules 2>&1
    $code = $LASTEXITCODE
    $ErrorActionPreference = $prev
    $lines = @($raw | ForEach-Object { "$_" })
    if ($code -ne 0) {
        throw "forge-admin --list-modules failed ($code): $($lines -join "`n")"
    }
    # Keep only forge.module.* lines (drop rustc/cargo warning noise).
    return @(
        $lines |
            ForEach-Object { $_.Trim() } |
            Where-Object { $_ -like "forge.module.*" } |
            Sort-Object
    )
}

function Assert-Same([string]$Label, [string[]]$Actual, [string[]]$Expected) {
    $a = ($Actual | Sort-Object) -join "`n"
    $e = ($Expected | Sort-Object) -join "`n"
    if ($a -ne $e) {
        throw @"
$Label mismatch
expected:
$e
actual:
$a
"@
    }
    Write-Host "OK $Label"
}

$core = @(
    "forge.module.storage",
    "forge.module.system",
    "forge.module.task"
)

Assert-Same "no-default-features" `
    (Get-ModuleList @("--no-default-features")) `
    $core

Assert-Same "profile-health" `
    (Get-ModuleList @("--no-default-features", "--features", "profile-health")) `
    ($core + @("forge.module.health"))

Assert-Same "profile-worker" `
    (Get-ModuleList @("--no-default-features", "--features", "profile-worker")) `
    ($core + @("forge.module.worker"))

Assert-Same "orders" `
    (Get-ModuleList @("--no-default-features", "--features", "orders")) `
    ($core + @("forge.module.orders"))

$all = $core + @(
    "forge.module.crm",
    "forge.module.health",
    "forge.module.orders",
    "forge.module.worker"
)
Assert-Same "all-features" `
    (Get-ModuleList @("--all-features")) `
    $all

Write-Host "registry matrix passed"
