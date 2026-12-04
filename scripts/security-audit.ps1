# Platform security + supply-chain gates (Plan 06 Task 4). Windows twin of security-audit.sh.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$threat = "docs/security/THREAT-MODEL.md"
$review = "docs/security/SECURITY-REVIEW.md"
$deny = "deny.toml"

Write-Host "== threat model coverage =="
if (-not (Test-Path $threat)) { throw "missing $threat" }
$required = @(
    "Session invalidation",
    "CSRF",
    "Tenant / row scope",
    "Field masking",
    "SSRF / outbound URL policy",
    "File upload and content type",
    "Module / profile isolation",
    "Agent prompt / tool secret leakage",
    "Queue lease duplication",
    "Migration checksum"
)
$content = Get-Content -Raw $threat
foreach ($section in $required) {
    if ($content -notmatch [regex]::Escape("## $section")) {
        throw "missing threat-model section: ## $section"
    }
}

Write-Host "== security review doc =="
if (-not (Test-Path $review)) { throw "missing $review" }
$reviewText = Get-Content -Raw $review
if ($reviewText -notmatch "cargo deny") { throw "SECURITY-REVIEW missing cargo deny" }
if ($reviewText -notmatch "non-root") { throw "SECURITY-REVIEW missing non-root" }

Write-Host "== deny.toml present =="
if (-not (Test-Path $deny)) { throw "missing deny.toml" }

Write-Host "== container non-root =="
$docker = Get-Content -Raw "deploy/Dockerfile.api"
if ($docker -notmatch '(?m)^USER\s+forge') { throw "Dockerfile.api missing USER forge" }

Write-Host "== security headers =="
$nginx = Get-Content -Raw "deploy/nginx-spa.conf"
foreach ($header in @("X-Frame-Options", "X-Content-Type-Options", "Content-Security-Policy", "Referrer-Policy")) {
    if ($nginx -notmatch [regex]::Escape($header)) { throw "nginx missing $header" }
}

Write-Host "== production CORS posture =="
$corsHits = Get-ChildItem -Recurse -File apps, crates, deploy -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\target\\|\\node_modules\\' } |
    Select-String -Pattern "Access-Control-Allow-Origin" -ErrorAction SilentlyContinue
$wild = @($corsHits | Where-Object { $_.Line -match '\*' })
if ($wild.Count -gt 0) {
    $cred = Get-ChildItem -Recurse -File apps, crates, deploy -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -notmatch '\\target\\|\\node_modules\\' } |
        Select-String -Pattern 'allow_credentials\s*=\s*true|Access-Control-Allow-Credentials:\s*true' -ErrorAction SilentlyContinue
    if (@($cred).Count -gt 0) {
        throw "credentialed wildcard CORS detected"
    }
}

Write-Host "== trusted proxy and API exposure =="
$nginx = Get-Content -Raw "deploy/nginx-spa.conf"
if ($nginx -match '\$proxy_add_x_forwarded_for') {
    throw "nginx must overwrite X-Forwarded-For with `$remote_addr behind the single trusted proxy"
}
$compose = Get-Content -Raw "deploy/compose.yml"
if ($compose -notmatch '127\.0\.0\.1:3020:3020') {
    throw "compose must bind the API port to loopback; web reaches it over the service network"
}

Write-Host "== secret scanning (lightweight) =="
$secretPattern = "BEGIN RSA PRIVATE KEY|BEGIN OPENSSH PRIVATE KEY|BEGIN EC PRIVATE KEY|BEGIN PRIVATE KEY|AKIA[0-9A-Z]{16}"
# AWS documentation fixtures use access-key IDs ending in EXAMPLE (e.g. AKIAIOSFODNN7EXAMPLE).
$awsDocsExampleKey = "AKIA[0-9A-Z]*EXAMPLE"
$secretHits = @(Get-ChildItem -Recurse -File apps, crates, packages, scripts, deploy, examples, proto -ErrorAction SilentlyContinue |
    Where-Object {
        $_.FullName -notmatch '\\target\\|\\node_modules\\|\\\.git\\' -and
        $_.Name -notmatch '\.lock$' -and
        $_.Name -ne "pnpm-lock.yaml" -and
        $_.Name -notmatch '^security-audit\.(ps1|sh)$'
    } |
    Select-String -Pattern $secretPattern -ErrorAction SilentlyContinue |
    Where-Object { $_.Line -notmatch $awsDocsExampleKey })
if ($secretHits.Count -gt 0) {
    $secretHits | ForEach-Object { Write-Host $_ }
    throw "possible secret material found"
}

Write-Host "== dependency feature sanity =="
$rt = Get-Content -Raw "crates/runtime/forge-admin-runtime/Cargo.toml"
if ($rt -notmatch 'postgres\s*=\s*\[') { throw "forge-admin-runtime postgres feature wiring missing" }

Write-Host "== cargo deny =="
$denyOk = $false
try {
    cargo deny --version 2>$null | Out-Null
    if ($LASTEXITCODE -eq 0) { $denyOk = $true }
} catch { }
if ($denyOk) {
    cargo deny check licenses sources
    if ($LASTEXITCODE -ne 0) { throw "cargo deny failed" }
    $prevEapDeny = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $denyAdvOut = & cargo deny check bans advisories 2>&1 | ForEach-Object { "$_" }
        $denyAdvExit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEapDeny
    }
    $denyAdvOut | ForEach-Object { Write-Host $_ }
    if ($denyAdvExit -ne 0) {
        $denyAdvText = ($denyAdvOut -join "`n")
        if ($denyAdvText -match 'failed to fetch advisory database|failed to clone|Transport handshake failed|operation timed out|Connection was reset|Empty reply from server|Could not connect to server|Couldn.?t connect|Recv failure') {
            Write-Host "cargo deny advisories: advisory DB unreachable (network); soft-skip this run"
        } else {
            throw "cargo deny bans/advisories failed"
        }
    }
} else {
    Write-Host "cargo-deny not installed; install with: cargo install cargo-deny --locked"
    Write-Host "skipping cargo deny in this environment"
}

Write-Host "== cargo audit =="
$auditOk = $false
try {
    cargo audit -V 2>$null | Out-Null
    if ($LASTEXITCODE -eq 0) { $auditOk = $true }
} catch { }
if ($auditOk) {
    # Native tools often write progress to stderr; with $ErrorActionPreference=Stop
    # that becomes a terminating error unless we temporarily allow it.
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $auditOut = & cargo audit 2>&1 | ForEach-Object { "$_" }
        $auditExit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
    }
    $auditOut | ForEach-Object { Write-Host $_ }
    if ($auditExit -ne 0) {
        $auditText = ($auditOut -join "`n")
        if ($auditText -match 'couldn.?t fetch advisory database|Transport handshake failed|operation timed out|Connection was reset|failed to fetch advisory database|Empty reply from server|Could not connect to server') {
            Write-Host "cargo audit could not refresh advisory DB (network); skipping vulnerability verdict this run"
        } else {
            throw "cargo audit failed"
        }
    }
} else {
    Write-Host "cargo-audit not installed; install with: cargo install cargo-audit --locked"
    Write-Host "skipping cargo audit in this environment"
}

Write-Host "== compose / profile isolation =="
cargo test -p forge-compose --quiet
if ($LASTEXITCODE -ne 0) { throw "forge-compose tests failed" }
$dump = cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/api-minimal/profile.toml --check-profile 2>&1 | Out-String
if ($LASTEXITCODE -ne 0) { throw "api-minimal check-profile failed: $dump" }
if ($dump -notmatch "forge.module.health") { throw "api-minimal dump missing health" }
if ($dump -match "forge.module.system") { throw "api-minimal must not enable system" }

Write-Host "security-audit OK"
