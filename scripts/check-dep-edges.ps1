# ADR-001 / ADR-021 / PLATFORM-CONTRACTS: forbid illegal layer edges and Extension* revival.
# Usage:
#   pwsh scripts/check-dep-edges.ps1
#   pwsh scripts/check-dep-edges.ps1 -SelfTest
#   pwsh scripts/check-dep-edges.ps1 -FixturesOnly   # self-test without repo cargo metadata
#   pwsh scripts/check-dep-edges.ps1 -Fixture bad-module-dep   # expect FAIL (impl→impl)

param(
    [switch]$SelfTest,
    [switch]$FixturesOnly,
    [string]$Fixture
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

$SampleModules = @("forge-module-orders", "forge-module-crm")
$FixtureRoot = Join-Path $PSScriptRoot "fixtures/architecture-layers"
$ExpectedPath = Join-Path $FixtureRoot "expected.json"

function Get-LayerCategory {
    param(
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$ManifestRel
    )
    $rel = ($ManifestRel -replace '\\', '/').TrimStart('./')
    if ($rel -match '(^|/)crates/kernel/internal/') { return 'kernel-internal' }
    if ($rel -match '(^|/)crates/kernel/') { return 'kernel' }
    if ($rel -match '(^|/)crates/contracts/') { return 'contracts' }
    if ($rel -match '(^|/)crates/runtime/') { return 'runtime' }
    if ($rel -match '(^|/)crates/adapters/') { return 'adapter' }
    if ($rel -match '(^|/)crates/modules/') {
        # Plan 2: consumer/provider may depend on `*-api` only (never impl→impl).
        if ($Name -like '*-api' -or $Name -like 'forge-module-*-api') { return 'module-api' }
        if ($SampleModules -contains $Name) { return 'module-sample' }
        return 'module'
    }
    if ($rel -match '(^|/)apps/') { return 'profile' }
    if ($rel -match '(^|/)examples/') { return 'example' }
    if ($rel -match '(^|/)crates/compose/') { return 'compose' }
    if ($rel -match '(^|/)crates/testing/') { return 'testing' }
    if ($rel -match '(^|/)crates/tools/') { return 'tool' }
    if ($rel -match '(^|/)crates/umbrella/') { return 'umbrella' }
    return 'other'
}

function Get-LayerBanCode {
    param(
        [Parameter(Mandatory = $true)][string]$FromCategory,
        [Parameter(Mandatory = $true)][string]$ToCategory
    )
    $key = "$FromCategory->$ToCategory"
    switch ($key) {
        'kernel->contracts' { return 'ILLEGAL_EDGE:kernel->contracts' }
        'contracts->runtime' { return 'ILLEGAL_EDGE:contracts->runtime' }
        'runtime->module' { return 'ILLEGAL_EDGE:runtime->module' }
        'runtime->module-sample' { return 'ILLEGAL_EDGE:runtime->module' }
        'adapter->profile' { return 'ILLEGAL_EDGE:adapter->app' }
        'module->module-sample' { return 'ILLEGAL_EDGE:module->module-sample' }
        'module-sample->module' { return 'ILLEGAL_EDGE:module->module-sample' }
        'module-sample->module-sample' { return 'ILLEGAL_EDGE:module->module-sample' }
        'module->module' { return 'ILLEGAL_EDGE:module->module' }
        'module-api->module' { return 'ILLEGAL_EDGE:module-api->module' }
        'module-api->module-sample' { return 'ILLEGAL_EDGE:module-api->module' }
        'profile->kernel-internal' { return 'ILLEGAL_EDGE:profile->kernel-internal' }
        default { return $null }
    }
}

function Read-FixturePackages {
    param([Parameter(Mandatory = $true)][string]$FixtureDir)

    $pkgs = @{}
    $manifests = @{}
    $tomls = Get-ChildItem -Path $FixtureDir -Recurse -Filter Cargo.toml -ErrorAction Stop
    foreach ($toml in $tomls) {
        $raw = Get-Content -Raw -LiteralPath $toml.FullName
        if ($raw -notmatch '(?m)^name\s*=\s*"([^"]+)"') {
            throw "fixture Cargo.toml missing package name: $($toml.FullName)"
        }
        $name = $Matches[1]
        $rel = $toml.FullName.Substring($FixtureDir.Length).TrimStart('\', '/') -replace '\\', '/'
        $deps = New-Object System.Collections.Generic.List[string]
        if ($raw -match '(?ms)^\[dependencies\]\s*(.*?)(?=^\[|\z)') {
            $section = $Matches[1]
            foreach ($m in [regex]::Matches($section, '(?m)^([A-Za-z0-9_-]+)\s*=')) {
                $deps.Add($m.Groups[1].Value) | Out-Null
            }
        }
        $pkgs[$name] = @($deps)
        $manifests[$name] = $rel
    }
    return @{ Packages = $pkgs; Manifests = $manifests }
}

function Get-PackageRuleViolations {
    param(
        [Parameter(Mandatory = $true)]$Packages
    )

    $capability = @(
        "forge-web", "forge-web-axum", "forge-config", "forge-admin-runtime", "forge-agent",
        "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs",
        "forge-analytics", "forge-model"
    )
    $adminModules = @(
        "forge-module-system", "forge-module-task", "forge-module-storage",
        "forge-module-messaging", "forge-module-messaging-api",
        "forge-module-integrations", "forge-module-member",
        "forge-module-orders", "forge-module-crm", "forge-admin-server"
    )
    $profileModules = @("forge-module-health", "forge-module-worker")
    $apps = @(
        "forge-admin-server", "forge-module-orders", "forge-module-crm",
        "forge-module-health", "forge-module-worker",
        "agent-cli", "jobs-cli", "minimal-kernel", "forge-api", "golden-path"
    )
    $adapters = @("forge-web-axum", "forge-data-postgres", "forge-auth-oidc", "forge-auth-saml")
    $dbDrivers = @("sqlx", "redis", "diesel", "sea-orm", "tokio-postgres", "postgres", "mysql", "rusqlite")
    $uiFrameworks = @("leptos", "yew", "dioxus", "egui", "iced", "tauri")
    $extensionDead = @(
        "forge-extension-api", "forge-extension-host", "forge-extension-remote", "forge-extension-testkit"
    )
    $frameworkNoHost = $capability + $adminModules + $profileModules + @("forge-contracts", "forge-testkit", "forge-compose")

    $rules = @{
        "forge-contracts"      = $capability + $adapters + $adminModules + $profileModules + $apps + $dbDrivers + $uiFrameworks + $extensionDead + @("forge-testkit", "forge-compose")
        "forge-kernel"         = $frameworkNoHost + $adapters + $apps + $extensionDead
        "forge-compose"        = $adminModules + $apps + $extensionDead + @("forge-web", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data", "forge-model")
        "forge-model"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data") + $adminModules + $extensionDead
        "forge-web"            = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
        "forge-config"         = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules + $apps + $extensionDead
        "forge-data"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres", "forge-obs") + $adminModules + $extensionDead
        "forge-data-postgres"  = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-obs") + $adminModules + $extensionDead
        "forge-agent"          = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
        "forge-jobs"           = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-obs") + $adminModules + $extensionDead
        "forge-obs"            = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules + $extensionDead
        "forge-auth"           = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
        "forge-admin-runtime"  = $adminModules + $extensionDead
        "forge-module-system"  = @("forge-module-orders", "forge-module-crm", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-admin-server") + $extensionDead
        "forge-module-task"    = @("forge-module-orders", "forge-module-crm", "forge-module-system", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-admin-server") + $extensionDead
        "forge-module-storage" = @("forge-module-orders", "forge-module-crm", "forge-module-system", "forge-module-task", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-admin-server") + $extensionDead
        "forge-module-messaging" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-integrations", "forge-module-member", "forge-module-orders", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-messaging-api" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-orders", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-integrations" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-member", "forge-module-orders", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-member" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-orders", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-orders"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-crm"     = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-orders", "forge-admin-server") + $extensionDead
        "forge-module-health"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-orders", "forge-module-crm", "forge-module-worker", "forge-admin-server") + $extensionDead
        "forge-module-worker"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-orders", "forge-module-crm", "forge-module-health", "forge-admin-server") + $extensionDead
        "agent-cli"            = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-jobs") + $adminModules + $extensionDead
        "jobs-cli"             = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent") + $adminModules + $extensionDead
        "minimal-kernel"       = @("forge-web", "forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs") + $adminModules + $extensionDead
        "forge-api"            = @("forge-web", "forge-web-axum", "forge-auth", "forge-data", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres") + $adminModules + $extensionDead
        "forge-mcp"            = $adminModules + $apps + $extensionDead + @("forge-agent", "forge-jobs", "forge-obs", "forge-compose", "forge-capability-catalog", "forge-capabilities")
    }

    $violations = New-Object System.Collections.Generic.List[string]
    foreach ($pkg in $rules.Keys) {
        if (-not $Packages.ContainsKey($pkg)) { continue }
        $actual = @($Packages[$pkg])
        foreach ($banned in $rules[$pkg]) {
            if ($actual -contains $banned) {
                $violations.Add("$pkg -> $banned") | Out-Null
            }
        }
    }

    foreach ($pkg in $Packages.Keys) {
        foreach ($dead in $extensionDead) {
            if (@($Packages[$pkg]) -contains $dead) {
                $violations.Add("$pkg -> $dead (Extension worldview deleted)") | Out-Null
            }
        }
    }

    return $violations
}

function Get-LayerEdgeViolations {
    param(
        [Parameter(Mandatory = $true)]$Packages,
        [Parameter(Mandatory = $true)]$Manifests
    )

    $violations = New-Object System.Collections.Generic.List[string]
    foreach ($pkg in $Packages.Keys) {
        if (-not $Manifests.ContainsKey($pkg)) { continue }
        $fromCat = Get-LayerCategory -Name $pkg -ManifestRel ([string]$Manifests[$pkg])
        foreach ($dep in @($Packages[$pkg])) {
            if (-not $Manifests.ContainsKey($dep)) { continue }
            $toCat = Get-LayerCategory -Name $dep -ManifestRel ([string]$Manifests[$dep])
            $code = Get-LayerBanCode -FromCategory $fromCat -ToCategory $toCat
            if ($code) {
                $violations.Add("${code}: $pkg -> $dep") | Out-Null
            }
        }
    }
    return $violations
}

function Get-McpSourceViolations {
    $violations = New-Object System.Collections.Generic.List[string]
    $mcpRoot = "crates/tools/forge-mcp"
    if (Test-Path $mcpRoot) {
        $hits = Get-ChildItem -Path $mcpRoot -Recurse -Include *.rs -ErrorAction SilentlyContinue |
            Select-String -Pattern 'CapabilityCatalog|forge_capability' -ErrorAction SilentlyContinue
        if ($hits) {
            foreach ($h in $hits) {
                $violations.Add("forge-mcp source references Capability catalog: $($h.Path):$($h.LineNumber)") | Out-Null
            }
        }
    }
    return $violations
}

function Get-RepoPackageGraph {
    $metaJson = cargo metadata --format-version 1 --no-deps 2>&1
    if ($LASTEXITCODE -ne 0) {
        Write-Error "cargo metadata failed: $metaJson"
    }
    $meta = $metaJson | ConvertFrom-Json
    $root = (Get-Location).Path
    $pkgs = @{}
    $manifests = @{}
    foreach ($p in $meta.packages) {
        if ($p.source) { continue }
        $deps = @(
            $p.dependencies |
                Where-Object {
                    -not $_.optional -and
                    $_.kind -ne 'dev' -and
                    $_.kind -ne 'build'
                } |
                ForEach-Object { $_.name }
        )
        $pkgs[$p.name] = $deps
        $manifestRel = $p.manifest_path
        if ($manifestRel.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) {
            $manifestRel = $manifestRel.Substring($root.Length).TrimStart('\', '/')
        }
        $manifests[$p.name] = ($manifestRel -replace '\\', '/')
    }
    return @{ Packages = $pkgs; Manifests = $manifests }
}

function Invoke-FixtureSelfTest {
    if (-not (Test-Path -LiteralPath $ExpectedPath)) {
        throw "missing architecture-layers expected.json: $ExpectedPath"
    }
    $expected = Get-Content -Raw -LiteralPath $ExpectedPath | ConvertFrom-Json
    $failures = New-Object System.Collections.Generic.List[string]
    $acceptedGaps = New-Object System.Collections.Generic.List[string]

    foreach ($fx in $expected.fixtures) {
        $dir = Join-Path $FixtureRoot $fx.id
        if (-not (Test-Path -LiteralPath $dir)) {
            $failures.Add("fixture directory missing: $($fx.id)") | Out-Null
            continue
        }
        $graph = Read-FixturePackages -FixtureDir $dir
        $layerHits = @(Get-LayerEdgeViolations -Packages $graph.Packages -Manifests $graph.Manifests)
        $ruleHits = @(Get-PackageRuleViolations -Packages $graph.Packages)
        $all = @($layerHits + $ruleHits)
        $matched = $all | Where-Object {
            $_ -like "$($fx.code):*" -or
            $_ -eq $fx.edge -or
            $_ -like "$($fx.edge)*"
        }
        if (-not $matched) {
            $acceptedGaps.Add("$($fx.id) accepted illegal edge ($($fx.code) / $($fx.edge))") | Out-Null
            $failures.Add("fixture $($fx.id): expected violation $($fx.code) not reported; got: [$($all -join '; ')]") | Out-Null
        }
    }

    return @{ Failures = $failures; Gaps = $acceptedGaps }
}

# --- main ---

if ($Fixture) {
    $dir = Join-Path $PSScriptRoot "fixtures/$Fixture"
    if (-not (Test-Path -LiteralPath $dir)) {
        Write-Error "unknown fixture: $Fixture (expected under scripts/fixtures/)"
    }
    $graph = Read-FixturePackages -FixtureDir $dir
    $violations = New-Object System.Collections.Generic.List[string]
    foreach ($v in @(Get-PackageRuleViolations -Packages $graph.Packages)) {
        $violations.Add($v) | Out-Null
    }
    foreach ($v in @(Get-LayerEdgeViolations -Packages $graph.Packages -Manifests $graph.Manifests)) {
        $violations.Add($v) | Out-Null
    }
    if ($violations.Count -gt 0) {
        Write-Host "fixture '${Fixture}' dependency edge violations:" -ForegroundColor Red
        $violations | Select-Object -Unique | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
        exit 1
    }
    Write-Host "fixture '${Fixture}': no dependency violations (unexpected for bad-* fixtures)."
    exit 0
}

if ($FixturesOnly) {
    $result = Invoke-FixtureSelfTest
    if ($result.Failures.Count -gt 0) {
        Write-Host "architecture-layers fixture gaps/failures:" -ForegroundColor Yellow
        $result.Failures | ForEach-Object { Write-Host "  $_" -ForegroundColor Yellow }
        if ($result.Gaps.Count -gt 0) {
            Write-Host "confirmed gaps before layer enforcement: $($result.Gaps.Count)" -ForegroundColor Yellow
        }
        exit 1
    }
    Write-Host "architecture-layers fixtures OK ($((Get-Content -Raw $ExpectedPath | ConvertFrom-Json).fixtures.Count) cases)."
    exit 0
}

if (-not $FixturesOnly) {
    $graph = Get-RepoPackageGraph
    $violations = New-Object System.Collections.Generic.List[string]
    foreach ($v in @(Get-PackageRuleViolations -Packages $graph.Packages)) {
        $violations.Add($v) | Out-Null
    }
    foreach ($v in @(Get-LayerEdgeViolations -Packages $graph.Packages -Manifests $graph.Manifests)) {
        $violations.Add($v) | Out-Null
    }
    foreach ($v in @(Get-McpSourceViolations)) {
        $violations.Add($v) | Out-Null
    }

    if ($violations.Count -gt 0) {
        Write-Host "ADR-001 dependency edge violations:" -ForegroundColor Red
        $violations | Select-Object -Unique | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
        exit 1
    }

    Write-Host "ADR-001 dependency edges OK ($($graph.Packages.Count) local packages)."
}

if ($SelfTest) {
    $result = Invoke-FixtureSelfTest
    if ($result.Failures.Count -gt 0) {
        Write-Host "architecture-layers fixture self-test FAILED:" -ForegroundColor Red
        $result.Failures | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
        exit 1
    }
    Write-Host "architecture-layers fixture self-test OK."
}
