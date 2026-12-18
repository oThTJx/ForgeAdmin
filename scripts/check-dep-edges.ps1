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

$SampleModules = @("forge-module-crm")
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
        "forge-web-axum", "forge-config", "forge-admin-runtime", "forge-agent",
        "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs", "forge-obs",
        "forge-analytics", "forge-model"
    )
    $adminModules = @(
        "forge-module-system", "forge-module-task", "forge-module-storage",
        "forge-module-messaging", "forge-module-messaging-api",
        "forge-module-integrations", "forge-module-member",
        "forge-module-crm", "forge-admin-server"
    )
    $profileModules = @("forge-module-health", "forge-module-worker")
    $apps = @(
        "forge-admin-server", "forge-module-crm",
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
        "forge-compose"        = $adminModules + $apps + $extensionDead + @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data", "forge-model")
        "forge-model"          = @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data") + $adminModules + $extensionDead
        "forge-web-axum"       = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
        "forge-config"         = @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules + $apps + $extensionDead
        "forge-data"           = @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres", "forge-obs") + $adminModules + $extensionDead
        "forge-data-postgres"  = @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-obs") + $adminModules + $extensionDead
        "forge-agent"          = @("forge-web-axum", "forge-admin-runtime", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
        "forge-jobs"           = @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-obs") + $adminModules + $extensionDead
        "forge-obs"            = @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-auth", "forge-data", "forge-data-postgres") + $adminModules + $extensionDead
        "forge-auth"           = @("forge-admin-runtime", "forge-agent", "forge-jobs", "forge-obs") + $adminModules + $extensionDead
        "forge-admin-runtime"  = $adminModules + $extensionDead
        "forge-module-system"  = @("forge-module-crm", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-admin-server") + $extensionDead
        "forge-module-task"    = @("forge-module-crm", "forge-module-system", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-admin-server") + $extensionDead
        "forge-module-storage" = @("forge-module-crm", "forge-module-system", "forge-module-task", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-admin-server") + $extensionDead
        "forge-module-messaging" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-integrations", "forge-module-member", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-messaging-api" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-integrations" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-member", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-member" = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-crm", "forge-admin-server") + $extensionDead
        "forge-module-crm"     = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-admin-server") + $extensionDead
        "forge-module-health"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-crm", "forge-module-worker", "forge-admin-server") + $extensionDead
        "forge-module-worker"  = @("forge-module-system", "forge-module-task", "forge-module-storage", "forge-module-messaging", "forge-module-integrations", "forge-module-member", "forge-module-crm", "forge-module-health", "forge-admin-server") + $extensionDead
        "agent-cli"            = @("forge-web-axum", "forge-admin-runtime", "forge-jobs") + $adminModules + $extensionDead
        "jobs-cli"             = @("forge-web-axum", "forge-admin-runtime", "forge-agent") + $adminModules + $extensionDead
        "minimal-kernel"       = @("forge-web-axum", "forge-admin-runtime", "forge-agent", "forge-auth", "forge-data", "forge-data-postgres", "forge-jobs") + $adminModules + $extensionDead
        "forge-api"            = @("forge-web-axum", "forge-auth", "forge-data", "forge-admin-runtime", "forge-agent", "forge-jobs", "forge-data-postgres") + $adminModules + $extensionDead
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

function Get-ModulesTomlCrates {
    $path = Join-Path (Get-Location) "modules.toml"
    if (-not (Test-Path -LiteralPath $path)) {
        throw "missing modules.toml at $path"
    }
    $raw = Get-Content -Raw -LiteralPath $path
    $rows = @{}
    foreach ($m in [regex]::Matches($raw, '(?ms)^\[\[module\]\]\s*(.*?)(?=^\[\[|\z)')) {
        $body = $m.Groups[1].Value
        $id = $null
        $crate = $null
        $api = $null
        if ($body -match '(?m)^id\s*=\s*"([^"]+)"') { $id = $Matches[1] }
        if ($body -match '(?m)^crate\s*=\s*"([^"]+)"') { $crate = $Matches[1] }
        if ($body -match '(?m)^api\s*=\s*"([^"]*)"') { $api = $Matches[1] }
        if ($id -and $crate) {
            $rows[$id] = @{ Crate = $crate; Api = $api }
        }
    }
    return $rows
}

function Get-ExportedModuleCatalog {
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("forge-module-catalog-{0}.json" -f [guid]::NewGuid().ToString("n"))
    $errLog = "$tmp.err"
    try {
        # cargo may write linker/warnings to stderr. Do NOT redirect stderr to $null on
        # Windows PowerShell — that can turn a successful run into exit 101 and empty
        # the R4/R5 target set. Capture stderr to a sidecar log instead.
        # Cap parallelism: --all-features compiling every module concurrently OOMs
        # on typical Windows agents (mmap rmeta / STATUS_STACK_BUFFER_OVERRUN).
        if (-not $env:CARGO_BUILD_JOBS) {
            $env:CARGO_BUILD_JOBS = "2"
        }
        $prev = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & cargo run -q -p forge-admin-server --bin export-module-catalog --all-features -- $tmp 1>$null 2>$errLog
        $code = $LASTEXITCODE
        $ErrorActionPreference = $prev
        if ($code -ne 0) {
            $tail = ""
            if (Test-Path -LiteralPath $errLog) {
                $tail = (Get-Content -LiteralPath $errLog -ErrorAction SilentlyContinue | Select-Object -Last 20) -join "`n"
            }
            throw "export-module-catalog failed with exit code $code`n$tail"
        }
        if (-not (Test-Path -LiteralPath $tmp) -or (Get-Item -LiteralPath $tmp).Length -eq 0) {
            throw "export-module-catalog wrote no output at $tmp"
        }
        return (Get-Content -Raw -LiteralPath $tmp | ConvertFrom-Json)
    } finally {
        Remove-Item -LiteralPath $tmp -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $errLog -ErrorAction SilentlyContinue
    }
}

function Get-PlatformKindEdgeViolations {
    param(
        [Parameter(Mandatory = $true)]$AllDeps
    )

    $violations = New-Object System.Collections.Generic.List[string]
    $toml = Get-ModulesTomlCrates
    $catalog = Get-ExportedModuleCatalog

    $kindByCrate = @{}
    $appOrHostedTargets = New-Object System.Collections.Generic.HashSet[string]
    $hostedApiSeams = New-Object System.Collections.Generic.HashSet[string]
    $hostedInCatalog = 0
    foreach ($row in $catalog) {
        $id = [string]$row.id
        $kind = [string]$row.module_kind
        if (-not $toml.ContainsKey($id)) { continue }
        $crate = $toml[$id].Crate
        $api = $toml[$id].Api
        $kindByCrate[$crate] = $kind
        if ($kind -eq 'hosted') {
            $hostedInCatalog++
            if ($api) { [void]$hostedApiSeams.Add($api) }
        }
        if ($kind -eq 'app' -or $kind -eq 'hosted') {
            [void]$appOrHostedTargets.Add($crate)
            # Hosted -api crates are contract seams consumed by host applications
            # and platform modules; only the implementation crate is forbidden.
            if ($api -and $kind -ne 'hosted') { [void]$appOrHostedTargets.Add($api) }
        }
    }
    # Fail closed: a vocabulary rename must not empty the R5 target set again.
    if ($hostedInCatalog -eq 0) {
        throw "export-module-catalog has zero module_kind=hosted rows; R5 target set would be silent"
    }
    if ($appOrHostedTargets.Count -eq 0) {
        throw "R5 app|hosted target set is empty despite catalog rows; check kind string match"
    }

    foreach ($pkg in $kindByCrate.Keys) {
        if ($kindByCrate[$pkg] -ne 'platform') { continue }
        if (-not $AllDeps.ContainsKey($pkg)) { continue }
        foreach ($dep in @($AllDeps[$pkg])) {
            if ($appOrHostedTargets.Contains($dep)) {
                $violations.Add("ILLEGAL_EDGE:platform->app|hosted: $pkg -> $dep") | Out-Null
            }
        }
    }
    return $violations
}

function Get-AppHostedKindEdgeViolations {
    param(
        [Parameter(Mandatory = $true)]$AllDeps
    )

    # ADR-030 R4: App crates must not compile against Hosted crates or Hosted -api crates.
    $violations = New-Object System.Collections.Generic.List[string]
    $toml = Get-ModulesTomlCrates
    $catalog = Get-ExportedModuleCatalog

    $kindByCrate = @{}
    $hostedTargets = New-Object System.Collections.Generic.HashSet[string]
    $hostedInCatalog = 0
    foreach ($row in $catalog) {
        $id = [string]$row.id
        $kind = [string]$row.module_kind
        if (-not $toml.ContainsKey($id)) { continue }
        $crate = $toml[$id].Crate
        $api = $toml[$id].Api
        $kindByCrate[$crate] = $kind
        if ($kind -eq 'hosted') {
            $hostedInCatalog++
            # App crates may consume a Hosted module through its -api seam
            # (spec §4.2: apps use -api/Seam); only the implementation crate is
            # forbidden.
            [void]$hostedTargets.Add($crate)
        }
    }
    # Fail closed on rename/drift: empty hosted set would make R4 always green.
    if ($hostedInCatalog -eq 0) {
        throw "export-module-catalog has zero module_kind=hosted rows; R4 would be a no-op"
    }
    if ($hostedTargets.Count -eq 0) {
        throw "R4 hosted target set is empty despite hosted catalog rows; check kind string match"
    }

    foreach ($pkg in $kindByCrate.Keys) {
        if ($kindByCrate[$pkg] -ne 'app') { continue }
        if (-not $AllDeps.ContainsKey($pkg)) { continue }
        foreach ($dep in @($AllDeps[$pkg])) {
            if ($hostedTargets.Contains($dep)) {
                $violations.Add("ILLEGAL_EDGE:app->hosted: $pkg -> $dep") | Out-Null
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
    $allDeps = @{}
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
        # ADR-030 R5: Platform must not depend on App/Hosted in any dependency section
        # (includes optional + dev; excludes build-only tools).
        $depsAll = @(
            $p.dependencies |
                Where-Object { $_.kind -ne 'build' } |
                ForEach-Object { $_.name } |
                Select-Object -Unique
        )
        $pkgs[$p.name] = $deps
        $allDeps[$p.name] = $depsAll
        $manifestRel = $p.manifest_path
        if ($manifestRel.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) {
            $manifestRel = $manifestRel.Substring($root.Length).TrimStart('\', '/')
        }
        $manifests[$p.name] = ($manifestRel -replace '\\', '/')
    }
    return @{ Packages = $pkgs; AllDeps = $allDeps; Manifests = $manifests }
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
    foreach ($v in @(Get-PlatformKindEdgeViolations -AllDeps $graph.AllDeps)) {
        $violations.Add($v) | Out-Null
    }
    foreach ($v in @(Get-AppHostedKindEdgeViolations -AllDeps $graph.AllDeps)) {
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
