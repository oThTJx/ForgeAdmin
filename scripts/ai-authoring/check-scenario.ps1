# Structural AI-authoring scenario checker (Plan 3B Task 4).
param(
    [Parameter(Mandatory = $true)]
    [string]$Scenario,
    [switch]$RunGates
)

$ErrorActionPreference = "Stop"
# This script lives in <repo>/scripts/ai-authoring/
$Harness = $PSScriptRoot
$Root = (Resolve-Path (Join-Path $Harness "../..")).Path
if (-not (Test-Path (Join-Path $Root "Cargo.toml"))) {
    throw "workspace Cargo.toml not found above $Harness"
}
$ScenariosDir = Join-Path $Harness "scenarios"
$FixturesDir = Join-Path $Harness "fixtures"

function Parse-Scenario([string]$Path) {
    $raw = Get-Content -Raw -Path $Path
    if ($raw -notmatch '(?s)\A---\r?\n(.*?)\r?\n---') {
        throw "scenario missing YAML front-matter: $Path"
    }
    $yaml = $Matches[1]
    $meta = [ordered]@{
        id                 = $null
        fixture            = $null
        required_files     = New-Object System.Collections.Generic.List[string]
        required_patterns  = New-Object System.Collections.Generic.List[string]
        rejected_patterns  = New-Object System.Collections.Generic.List[string]
        gates              = New-Object System.Collections.Generic.List[string]
    }
    $mode = $null
    foreach ($line in ($yaml -split "`r?`n")) {
        if ($line -match '^\s*#') { continue }
        if ($line -match '^(id|fixture):\s*(.+)\s*$') {
            $meta[$Matches[1]] = $Matches[2].Trim().Trim('"')
            $mode = $null
            continue
        }
        if ($line -match '^(required_files|required_patterns|rejected_patterns|gates):\s*$') {
            $mode = $Matches[1]
            continue
        }
        if ($mode -and $line -match '^\s*-\s*(.+)\s*$') {
            $val = $Matches[1].Trim().Trim('"')
            [void]$meta[$mode].Add($val)
            continue
        }
        if ($line.Trim() -eq "") { continue }
        $mode = $null
    }
    if (-not $meta.id -or -not $meta.fixture) {
        throw "scenario requires id and fixture: $Path"
    }
    return $meta
}

function Invoke-Check([hashtable]$Meta) {
    $fixtureRoot = Join-Path $FixturesDir $Meta.fixture
    $errors = New-Object System.Collections.Generic.List[string]

    if (-not (Test-Path $fixtureRoot)) {
        $errors.Add("fixture directory missing: $($Meta.fixture)")
        return $errors
    }

    foreach ($rel in $Meta.required_files) {
        $full = Join-Path $fixtureRoot ($rel -replace '/', [IO.Path]::DirectorySeparatorChar)
        if (-not (Test-Path $full)) {
            $errors.Add("required file missing: $rel")
        }
    }

    $files = Get-ChildItem -Path $fixtureRoot -Recurse -File -ErrorAction SilentlyContinue
    $corpus = New-Object System.Text.StringBuilder
    foreach ($f in $files) {
        $text = Get-Content -Raw -Path $f.FullName -ErrorAction SilentlyContinue
        if ($null -eq $text) { continue }
        [void]$corpus.AppendLine($text)
        foreach ($pat in $Meta.rejected_patterns) {
            if ($text -match [regex]::Escape($pat)) {
                $rel = $f.FullName.Substring($fixtureRoot.Length).TrimStart('\', '/')
                $errors.Add("rejected pattern '$pat' in $rel")
            }
        }
    }
    $allText = $corpus.ToString()
    foreach ($pat in $Meta.required_patterns) {
        if ($allText -notmatch [regex]::Escape($pat)) {
            $errors.Add("required pattern missing across fixture: $pat")
        }
    }

    if ($RunGates -and $Meta.gates.Count -gt 0) {
        Push-Location $Root
        try {
            foreach ($gate in $Meta.gates) {
                Write-Host "== gate: $gate =="
                Invoke-Expression $gate
                if ($LASTEXITCODE -ne 0) {
                    $errors.Add("gate failed ($LASTEXITCODE): $gate")
                }
            }
        } finally {
            Pop-Location
        }
    }

    return $errors
}

if ($Scenario -eq "AllFixtures") {
    $ids = Get-ChildItem $ScenariosDir -Filter "*.md" |
        ForEach-Object { $_.BaseName } |
        Where-Object { $_ -ne "incomplete" }
    $failed = $false
    foreach ($id in $ids) {
        Write-Host "== scenario $id =="
        $meta = Parse-Scenario (Join-Path $ScenariosDir "$id.md")
        $errs = Invoke-Check $meta
        if ($errs.Count -gt 0) {
            $failed = $true
            $errs | ForEach-Object { Write-Host "FAIL: $_" }
        } else {
            Write-Host "PASS"
        }
    }
    if ($failed) { exit 1 }
    Write-Host "AllFixtures OK"
    exit 0
}

$scenarioPath = Join-Path $ScenariosDir "$Scenario.md"
if (-not (Test-Path $scenarioPath)) {
    throw "unknown scenario: $Scenario"
}
$meta = Parse-Scenario $scenarioPath
$errs = Invoke-Check $meta
if ($errs.Count -gt 0) {
    # Negative harness (`incomplete`) is *supposed* to fail; use EXPECTED so
    # operators do not mistake intentional failures for standards regressions.
    $prefix = if ($Scenario -eq "incomplete") { "EXPECTED" } else { "FAIL" }
    $errs | ForEach-Object { Write-Host "${prefix}: $_" }
    exit 1
}
Write-Host "PASS scenario=$Scenario"
exit 0
