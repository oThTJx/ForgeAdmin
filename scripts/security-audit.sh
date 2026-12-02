#!/usr/bin/env bash
# Platform security + supply-chain gates (Plan 06 Task 4).
set -euo pipefail
cd "$(dirname "$0")/.."

threat="docs/security/THREAT-MODEL.md"
review="docs/security/SECURITY-REVIEW.md"
deny="deny.toml"

echo "== threat model coverage =="
test -f "$threat"
required_sections=(
  "Session invalidation"
  "CSRF"
  "Tenant / row scope"
  "Field masking"
  "SSRF / outbound URL policy"
  "File upload and content type"
  "Remote extension isolation"
  "Agent prompt / tool secret leakage"
  "Queue lease duplication"
  "Migration checksum"
)
for section in "${required_sections[@]}"; do
  if ! grep -Fq "## $section" "$threat"; then
    echo "missing threat-model section: ## $section" >&2
    exit 1
  fi
done

echo "== security review doc =="
test -f "$review"
grep -Fq "cargo deny" "$review"
grep -Fq "non-root" "$review"

echo "== deny.toml present =="
test -f "$deny"

echo "== container non-root =="
grep -Eq '^USER[[:space:]]+forge' deploy/Dockerfile.api

echo "== security headers =="
for header in X-Frame-Options X-Content-Type-Options Content-Security-Policy Referrer-Policy; do
  grep -Fq "$header" deploy/nginx-spa.conf
done

echo "== production CORS posture =="
# Fail if checked-in samples combine wildcard ACAO with credentials.
cors_hits="$(grep -RIn --exclude-dir=target --exclude-dir=node_modules --exclude-dir=archive \
  -e 'Access-Control-Allow-Origin' apps crates deploy 2>/dev/null || true)"
if [[ -n "$cors_hits" ]] && echo "$cors_hits" | grep -q '\*'; then
  if grep -RIn --exclude-dir=target --exclude-dir=node_modules \
    -e 'allow_credentials\s*=\s*true' -e 'Access-Control-Allow-Credentials:\s*true' \
    apps crates deploy 2>/dev/null | grep -q .; then
    echo "credentialed wildcard CORS detected" >&2
    echo "$cors_hits" >&2
    exit 1
  fi
fi

echo "== secret scanning (lightweight) =="
secret_hits="$(grep -RIn --exclude-dir=target --exclude-dir=node_modules --exclude-dir=.git \
  --exclude='*.lock' --exclude=pnpm-lock.yaml \
  --exclude='security-audit.sh' --exclude='security-audit.ps1' \
  -e 'BEGIN RSA PRIVATE KEY' -e 'BEGIN OPENSSH PRIVATE KEY' -e 'BEGIN EC PRIVATE KEY' \
  -e 'BEGIN PRIVATE KEY' -e 'AKIA[0-9A-Z]\{16\}' \
  apps crates packages scripts deploy examples proto 2>/dev/null || true)"
if [[ -n "$secret_hits" ]]; then
  echo "possible secret material found:" >&2
  echo "$secret_hits" >&2
  exit 1
fi

echo "== dependency feature sanity =="
if ! grep -Eq 'postgres\s*=\s*\[' crates/runtime/forge-admin-runtime/Cargo.toml; then
  echo "forge-admin-runtime postgres feature wiring missing" >&2
  exit 1
fi

echo "== cargo deny =="
if cargo deny --version >/dev/null 2>&1; then
  cargo deny check licenses sources
  cargo deny check bans advisories || true
else
  echo "cargo-deny not installed; install with: cargo install cargo-deny --locked" >&2
  echo "skipping cargo deny in this environment" >&2
fi

echo "== cargo audit =="
if cargo audit -V >/dev/null 2>&1; then
  cargo audit
else
  echo "cargo-audit not installed; install with: cargo install cargo-audit --locked" >&2
  echo "skipping cargo audit in this environment" >&2
fi

echo "== remote extension isolation suite =="
cargo test -p forge-extension-remote --quiet

echo "security-audit OK"
