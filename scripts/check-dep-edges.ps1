# ADR-001 / ADR-021 / ADR-030 / docs/PLATFORM-CONTRACTS.md: enforce the ALLOWED
# dependency-edge partial order, not a short banned list.
#
#   kernel <- contracts <- runtime <- modules (api then impl) <- compose <- apps/profile
#
# Adapters may depend only on kernel / contracts / runtime (never modules*, compose
# or apps). Everything outside the allowed set fails with the exact offending edge.
# The layer model, allowed matrix, visible allowlist, dead crates and source bans
# live in scripts/dep-edges.rules.json; the .sh twin runs this same implementation,
# so the two can never drift.
#
# Usage:
#   pwsh scripts/check-dep-edges.ps1
#   pwsh scripts/check-dep-edges.ps1 -SelfTest
#   pwsh scripts/check-dep-edges.ps1 -FixturesOnly   # fixtures without repo cargo metadata
#   pwsh scripts/check-dep-edges.ps1 -Fixture bad-module-dep   # expect FAIL

param(
    [switch]$SelfTest,
    [switch]$FixturesOnly,
    [string]$Fixture,
    [string]$RulesFile
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

if (-not $RulesFile) {
    $RulesFile = Join-Path $PSScriptRoot "dep-edges.rules.json"
}

$FixtureRoot = Join-Path $PSScriptRoot "fixtures/architecture-layers"
$ExpectedPath = Join-Path $FixtureRoot "expected.json"

function Read-DepEdgeRules {
    param([Parameter(Mandatory = $true)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        throw "missing shared dependency-edge rules: $Path (both check-dep-edges twins read this file)"
    }
    $raw = Get-Content -Raw -LiteralPath $Path
    try {
        $parsed = $raw | ConvertFrom-Json
    } catch {
        throw "invalid JSON in ${Path}: $($_.Exception.Message)"
    }
    $allowed = @{}
    $layerNames = New-Object System.Collections.Generic.HashSet[string]
    [void]$layerNames.Add('other')
    foreach ($rule in @($parsed.layers)) {
        [void]$layerNames.Add([string]$rule.layer)
        if ($rule.PSObject.Properties.Name -contains 'nameLayers') {
            foreach ($prop in $rule.nameLayers.PSObject.Properties) {
                [void]$layerNames.Add([string]$prop.Value)
            }
        }
        if ($rule.PSObject.Properties.Name -contains 'suffixLayers') {
            foreach ($prop in $rule.suffixLayers.PSObject.Properties) {
                [void]$layerNames.Add([string]$prop.Value)
            }
        }
    }
    foreach ($prop in $parsed.allowed.PSObject.Properties) {
        if (-not $layerNames.Contains($prop.Name)) {
            throw "scripts/dep-edges.rules.json: allowed layer '$($prop.Name)' is not produced by any classification rule"
        }
        foreach ($value in @($prop.Value)) {
            if (-not $layerNames.Contains([string]$value)) {
                throw "scripts/dep-edges.rules.json: allowed['$($prop.Name)'] names unknown layer '$value'"
            }
        }
        $allowed[$prop.Name] = @($prop.Value)
    }
    if (-not $parsed.allowed.PSObject.Properties['other']) {
        throw "scripts/dep-edges.rules.json: allowed.other = [] is required (unclassified layers must fail closed)"
    }
    $allowlist = @{}
    foreach ($row in @($parsed.allowlist)) {
        if (-not $row) { continue }
        foreach ($field in @('from', 'to', 'reason', 'adr')) {
            $value = $row.PSObject.Properties[$field]
            if (-not $value -or [string]::IsNullOrWhiteSpace([string]$value.Value)) {
                throw "scripts/dep-edges.rules.json: allowlist entry is missing '$field' (every exception needs a reason and an ADR)"
            }
        }
        if ([string]$row.adr -notmatch '^ADR-[0-9]{3}$') {
            throw "scripts/dep-edges.rules.json: allowlist entry $($row.from) -> $($row.to) must cite ADR-NNN, got '$($row.adr)'"
        }
        $allowlist["$($row.from)->$($row.to)"] = $row
    }
    return [pscustomobject]@{
        Layers     = @($parsed.layers)
        Allowed    = $allowed
        Allowlist  = $allowlist
        LayerNames = $layerNames
        DeadCrates = @($parsed.deadCrates)
        SourceBans = @($parsed.sourceBans)
    }
}

$script:Rules = Read-DepEdgeRules -Path $RulesFile

function Get-LayerCategory {
    param(
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$ManifestRel
    )
    $rel = ($ManifestRel -replace '\\', '/').TrimStart('./')
    foreach ($rule in @($script:Rules.Layers)) {
        $prefix = [string]$rule.prefix
        if (-not $rel.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)) {
            continue
        }
        if ($rule.PSObject.Properties.Name -contains 'nameLayers') {
            $mapped = $rule.nameLayers.PSObject.Properties[$Name]
            if ($mapped) { return [string]$mapped.Value }
        }
        if ($rule.PSObject.Properties.Name -contains 'suffixLayers') {
            foreach ($suffix in $rule.suffixLayers.PSObject.Properties) {
                if ($Name.EndsWith($suffix.Name, [System.StringComparison]::Ordinal)) {
                    return [string]$suffix.Value
                }
            }
        }
        return [string]$rule.layer
    }
    return 'other'
}

function New-DepGraph {
    param(
        [Parameter(Mandatory = $true)][hashtable]$Manifests,
        [Parameter(Mandatory = $true)]$DepRows
    )
    $sets = @{}
    foreach ($row in @($DepRows)) {
        $from = [string]$row.From
        if (-not $sets.ContainsKey($from)) {
            $sets[$from] = New-Object System.Collections.Generic.HashSet[string]
        }
        [void]$sets[$from].Add([string]$row.To)
    }
    $allDeps = @{}
    foreach ($pkg in $sets.Keys) { $allDeps[$pkg] = @($sets[$pkg]) }
    return [pscustomobject]@{
        Manifests = $Manifests
        DepRows   = $DepRows
        AllDeps   = $allDeps
    }
}

function Read-FixturePackages {
    param([Parameter(Mandatory = $true)][string]$FixtureDir)

    $manifests = @{}
    # ArrayList (not List[object]): Windows PowerShell 5.1's array subexpression
    # rejects List[object] with "Argument types do not match".
    $depRows = New-Object System.Collections.ArrayList
    $tomls = Get-ChildItem -Path $FixtureDir -Recurse -Filter Cargo.toml -ErrorAction Stop
    foreach ($toml in $tomls) {
        $raw = Get-Content -Raw -LiteralPath $toml.FullName
        if ($raw -notmatch '(?m)^name\s*=\s*"([^"]+)"') {
            throw "fixture Cargo.toml missing package name: $($toml.FullName)"
        }
        $name = $Matches[1]
        $rel = $toml.FullName.Substring($FixtureDir.Length).TrimStart('\', '/') -replace '\\', '/'
        $manifests[$name] = $rel
        if ($raw -match '(?ms)^\[dependencies\]\s*(.*?)(?=^\[|\z)') {
            $section = $Matches[1]
            foreach ($m in [regex]::Matches($section, '(?m)^([A-Za-z0-9_-]+)\s*=')) {
                $depRows.Add([pscustomobject]@{
                        From     = $name
                        To       = $m.Groups[1].Value
                        Kind     = 'normal'
                        Optional = $false
                    }) | Out-Null
            }
        }
    }
    return New-DepGraph -Manifests $manifests -DepRows $depRows
}

function Get-LayerEdgeReport {
    param([Parameter(Mandatory = $true)]$Graph)

    $violations = New-Object System.Collections.Generic.List[string]
    $allowlisted = New-Object System.Collections.Generic.List[string]
    $allowlistHits = New-Object System.Collections.Generic.List[string]
    $pairs = @{}
    foreach ($row in @($Graph.DepRows)) {
        $from = [string]$row.From
        $to = [string]$row.To
        if ($from -eq $to) { continue }
        # External crates (registry/git) are outside the workspace layer model.
        if (-not $Graph.Manifests.ContainsKey($to)) { continue }
        $key = "$from->$to"
        if (-not $pairs.ContainsKey($key)) {
            $pairs[$key] = [pscustomobject]@{
                From  = $from
                To    = $to
                Kinds = New-Object System.Collections.Generic.List[string]
            }
        }
        $label = if ($row.Kind -eq 'normal') {
            if ($row.Optional) { 'normal(optional)' } else { 'normal' }
        } else {
            [string]$row.Kind
        }
        if (-not $pairs[$key].Kinds.Contains($label)) {
            $pairs[$key].Kinds.Add($label) | Out-Null
        }
    }

    foreach ($pair in ($pairs.Values | Sort-Object From, To)) {
        $fromCat = Get-LayerCategory -Name $pair.From -ManifestRel ([string]$Graph.Manifests[$pair.From])
        $toCat = Get-LayerCategory -Name $pair.To -ManifestRel ([string]$Graph.Manifests[$pair.To])
        $edge = "$($pair.From) -> $($pair.To)"
        $kinds = (@($pair.Kinds) | Sort-Object) -join ', '
        $allowKey = "$($pair.From)->$($pair.To)"
        if ($script:Rules.Allowlist.ContainsKey($allowKey)) {
            $entry = $script:Rules.Allowlist[$allowKey]
            $allowlisted.Add("$edge  [$fromCat->$toCat; $kinds]  reason: $($entry.reason)  # $($entry.adr)") | Out-Null
            $allowlistHits.Add($allowKey) | Out-Null
            continue
        }
        $permitted = @()
        if ($script:Rules.Allowed.ContainsKey($fromCat)) {
            $permitted = @($script:Rules.Allowed[$fromCat])
        }
        if ($permitted -contains $toCat) { continue }
        $violations.Add("$edge  ILLEGAL_EDGE:${fromCat}->${toCat}  declared: $kinds") | Out-Null
    }
    return [pscustomobject]@{
        Violations     = $violations
        Allowlisted    = $allowlisted
        AllowlistHits  = $allowlistHits
    }
}

function Get-UnclassifiedViolations {
    param([Parameter(Mandatory = $true)]$Graph)
    $violations = New-Object System.Collections.Generic.List[string]
    foreach ($pkg in @($Graph.Manifests.Keys | Sort-Object)) {
        $category = Get-LayerCategory -Name $pkg -ManifestRel ([string]$Graph.Manifests[$pkg])
        if ($category -eq 'other') {
            $violations.Add("$pkg  UNCLASSIFIED_LAYER: local package matches no layer in scripts/dep-edges.rules.json ($($Graph.Manifests[$pkg]))") | Out-Null
        }
    }
    return $violations
}

function Get-DeadCrateViolations {
    param([Parameter(Mandatory = $true)]$Graph)
    $violations = New-Object System.Collections.Generic.List[string]
    foreach ($row in @($Graph.DepRows)) {
        if (@($script:Rules.DeadCrates) -contains [string]$row.To) {
            $violations.Add("$($row.From) -> $($row.To)  ILLEGAL_EDGE:extension-worldview-deleted  (Extension worldview deleted)") | Out-Null
        }
    }
    return $violations
}

function Get-SourceBanViolations {
    $violations = New-Object System.Collections.Generic.List[string]
    foreach ($ban in @($script:Rules.SourceBans)) {
        if (-not $ban) { continue }
        $path = [string]$ban.path
        if (-not (Test-Path -LiteralPath $path)) {
            $violations.Add("MISSING_SOURCE_BAN_SUBJECT: $path does not exist; its source ban in scripts/dep-edges.rules.json is unenforced") | Out-Null
            continue
        }
        $include = '*.rs'
        if ($ban.PSObject.Properties.Name -contains 'include') { $include = [string]$ban.include }
        $hits = Get-ChildItem -Path $path -Recurse -Include $include -ErrorAction SilentlyContinue |
            Select-String -Pattern ([string]$ban.pattern) -ErrorAction SilentlyContinue
        foreach ($hit in @($hits)) {
            $rel = $hit.Path.Substring((Get-Location).Path.Length + 1)
            $violations.Add("${rel}:$($hit.LineNumber)  SOURCE_BAN  $([string]$ban.message)") | Out-Null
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
        # This is a one-shot verification build; incremental state only fills the
        # agent disk (tens of GB) between gate runs.
        if (-not $env:CARGO_INCREMENTAL) {
            $env:CARGO_INCREMENTAL = "0"
        }
        $prev = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & cargo run -q -p forge-admin-server --bin export-module-catalog --all-features -- $tmp 1>$null 2>$errLog
        $code = $LASTEXITCODE
        $ErrorActionPreference = $prev
        if ($code -ne 0) {
            $tail = ""
            if (Test-Path -LiteralPath $errLog) {
                $tail = (Get-Content -LiteralPath $errLog -ErrorAction SilentlyContinue | Select-Object -Last 5) -join "; "
            }
            throw "export-module-catalog failed with exit code $code ($tail)"
        }
        if (-not (Test-Path -LiteralPath $tmp) -or (Get-Item -LiteralPath $tmp).Length -eq 0) {
            throw "export-module-catalog wrote no output at $tmp"
        }
        return @(Get-Content -Raw -LiteralPath $tmp | ConvertFrom-Json)
    } finally {
        Remove-Item -LiteralPath $tmp -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $errLog -ErrorAction SilentlyContinue
    }
}

function Get-PlatformKindEdgeViolations {
    param(
        [Parameter(Mandatory = $true)]$AllDeps,
        [Parameter(Mandatory = $true)]$Catalog
    )

    $violations = New-Object System.Collections.Generic.List[string]
    $toml = Get-ModulesTomlCrates

    $kindByCrate = @{}
    $appOrHostedTargets = New-Object System.Collections.Generic.HashSet[string]
    $hostedInCatalog = 0
    foreach ($row in @($Catalog)) {
        $id = [string]$row.id
        $kind = [string]$row.module_kind
        if (-not $toml.ContainsKey($id)) { continue }
        $crate = $toml[$id].Crate
        $api = $toml[$id].Api
        $kindByCrate[$crate] = $kind
        if ($kind -eq 'hosted') {
            $hostedInCatalog++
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
        [Parameter(Mandatory = $true)]$AllDeps,
        [Parameter(Mandatory = $true)]$Catalog
    )

    # ADR-030 R4: App crates must not compile against Hosted crates or Hosted -api crates.
    $violations = New-Object System.Collections.Generic.List[string]
    $toml = Get-ModulesTomlCrates

    $kindByCrate = @{}
    $hostedTargets = New-Object System.Collections.Generic.HashSet[string]
    $hostedInCatalog = 0
    foreach ($row in @($Catalog)) {
        $id = [string]$row.id
        $kind = [string]$row.module_kind
        if (-not $toml.ContainsKey($id)) { continue }
        $crate = $toml[$id].Crate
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
    $metaText = & cargo metadata --format-version 1 --no-deps 2>$null | Out-String
    if ($LASTEXITCODE -ne 0) {
        throw "cargo metadata failed (is the workspace intact?)"
    }
    $meta = $metaText | ConvertFrom-Json
    $root = (Get-Location).Path
    $manifests = @{}
    $depRows = New-Object System.Collections.ArrayList
    foreach ($p in $meta.packages) {
        if ($p.source) { continue }
        $manifestRel = $p.manifest_path
        if ($manifestRel.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) {
            $manifestRel = $manifestRel.Substring($root.Length).TrimStart('\', '/')
        }
        $manifests[$p.name] = ($manifestRel -replace '\\', '/')
        foreach ($dep in @($p.dependencies)) {
            $kind = if ($dep.kind) { [string]$dep.kind } else { 'normal' }
            # Build-script dependencies run on the host toolchain, not in the
            # product; normal and dev declarations both count as coupling.
            if ($kind -eq 'build') { continue }
            $depRows.Add([pscustomobject]@{
                    From     = [string]$p.name
                    To       = [string]$dep.name
                    Kind     = $kind
                    Optional = [bool]$dep.optional
                }) | Out-Null
        }
    }
    return New-DepGraph -Manifests $manifests -DepRows $depRows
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
        $report = Get-LayerEdgeReport -Graph $graph
        $all = @($report.Violations) + @(Get-DeadCrateViolations -Graph $graph)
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
    $report = Get-LayerEdgeReport -Graph $graph
    $violations = @(@($report.Violations) + @(Get-DeadCrateViolations -Graph $graph) | Select-Object -Unique)
    if ($violations.Count -gt 0) {
        Write-Host "fixture '${Fixture}' dependency edge violations:" -ForegroundColor Red
        $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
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

$graph = Get-RepoPackageGraph
$report = Get-LayerEdgeReport -Graph $graph
$violations = New-Object System.Collections.Generic.List[string]
foreach ($v in @($report.Violations)) { $violations.Add($v) | Out-Null }
foreach ($v in @(Get-UnclassifiedViolations -Graph $graph)) { $violations.Add($v) | Out-Null }
foreach ($v in @(Get-DeadCrateViolations -Graph $graph)) { $violations.Add($v) | Out-Null }
foreach ($v in @(Get-SourceBanViolations)) { $violations.Add($v) | Out-Null }

$catalog = $null
$catalogFailure = $null
try {
    $catalog = Get-ExportedModuleCatalog
} catch {
    $catalogFailure = (($_.Exception.Message -split "`n")[0]).Trim()
}
if ($null -ne $catalog) {
    foreach ($v in @(Get-PlatformKindEdgeViolations -AllDeps $graph.AllDeps -Catalog $catalog)) {
        $violations.Add($v) | Out-Null
    }
    foreach ($v in @(Get-AppHostedKindEdgeViolations -AllDeps $graph.AllDeps -Catalog $catalog)) {
        $violations.Add($v) | Out-Null
    }
} else {
    $violations.Add("CHECK_UNAVAILABLE  export-module-catalog failed; R4/R5 module-kind gates did not run: $catalogFailure") | Out-Null
}

# The allowlist must describe real debt: an entry whose edge no longer exists is
# stale and would otherwise hide a future inversion under the same key.
foreach ($key in @($script:Rules.Allowlist.Keys | Sort-Object)) {
    if (@($report.AllowlistHits) -notcontains $key) {
        $violations.Add("STALE_ALLOWLIST: $key is allowlisted but no such dependency edge exists; remove it from scripts/dep-edges.rules.json") | Out-Null
    }
}

if ($report.Allowlisted.Count -gt 0) {
    Write-Host "allowlisted dependency edges ($($report.Allowlisted.Count)) - visible debt, each carries a reason + ADR:" -ForegroundColor Yellow
    foreach ($line in $report.Allowlisted) { Write-Host "  $line" -ForegroundColor Yellow }
}

if ($violations.Count -gt 0) {
    $unique = @($violations | Select-Object -Unique)
    Write-Host "ADR-001 dependency edge violations ($($unique.Count)):" -ForegroundColor Red
    $unique | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    Write-Host "illegal edge classes:" -ForegroundColor Red
    $unique | ForEach-Object {
        if ($_ -match 'ILLEGAL_EDGE:([^\s]+)') { $Matches[1] }
    } | Group-Object | Sort-Object Name | ForEach-Object {
        Write-Host ("  {0}: {1}" -f $_.Name, $_.Count) -ForegroundColor Red
    }
    exit 1
}

Write-Host "ADR-001 dependency edges OK ($($graph.Manifests.Count) local packages, $($report.Allowlisted.Count) allowlisted)."

if ($SelfTest) {
    $result = Invoke-FixtureSelfTest
    if ($result.Failures.Count -gt 0) {
        Write-Host "architecture-layers fixture self-test FAILED:" -ForegroundColor Red
        $result.Failures | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
        exit 1
    }
    Write-Host "architecture-layers fixture self-test OK."
}
