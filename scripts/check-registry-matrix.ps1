# Compare forge-admin --list-modules output against expected ids per feature set.
# Keep in sync with modules.toml + apps/forge-admin/server/Cargo.toml features.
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
    "forge.module.integrations",
    "forge.module.messaging",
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

Assert-Same "crm" `
    (Get-ModuleList @("--no-default-features", "--features", "crm")) `
    ($core + @("forge.module.crm"))

Assert-Same "member" `
    (Get-ModuleList @("--no-default-features", "--features", "member")) `
    ($core + @("forge.module.member"))

Assert-Same "module-distribution" `
    (Get-ModuleList @("--no-default-features", "--features", "module-distribution")) `
    ($core + @("forge.module.distribution"))

# module-mall pulls module-distribution via Cargo feature deps.
Assert-Same "module-mall" `
    (Get-ModuleList @("--no-default-features", "--features", "module-mall")) `
    ($core + @("forge.module.distribution", "forge.module.mall"))

Assert-Same "module-affiliate" `
    (Get-ModuleList @("--no-default-features", "--features", "module-affiliate")) `
    ($core + @("forge.module.affiliate", "forge.module.distribution"))

Assert-Same "module-case-analysis" `
    (Get-ModuleList @("--no-default-features", "--features", "module-case-analysis")) `
    ($core + @("forge.module.case_analysis"))

Assert-Same "module-ai" `
    (Get-ModuleList @("--no-default-features", "--features", "module-ai")) `
    ($core + @("forge.module.ai"))

# module-assistant / assistant alias pulls module-ai.
Assert-Same "module-assistant" `
    (Get-ModuleList @("--no-default-features", "--features", "module-assistant")) `
    ($core + @("forge.module.ai", "forge.module.assistant"))

Assert-Same "assistant" `
    (Get-ModuleList @("--no-default-features", "--features", "assistant")) `
    ($core + @("forge.module.ai", "forge.module.assistant"))

$all = $core + @(
    "forge.module.affiliate",
    "forge.module.ai",
    "forge.module.assistant",
    "forge.module.case_analysis",
    "forge.module.crm",
    "forge.module.distribution",
    "forge.module.health",
    "forge.module.mall",
    "forge.module.member",
    "forge.module.orders",
    "forge.module.worker"
)
Assert-Same "all-features" `
    (Get-ModuleList @("--all-features")) `
    $all

Write-Host "registry matrix passed"
