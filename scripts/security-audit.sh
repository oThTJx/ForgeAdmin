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
  "Module / profile isolation"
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

echo "== trusted proxy and API exposure =="
if grep -q '\$proxy_add_x_forwarded_for' deploy/nginx-spa.conf; then
  echo "nginx must overwrite X-Forwarded-For with \$remote_addr behind the single trusted proxy" >&2
  exit 1
fi
if ! grep -q '127\.0\.0\.1:3020:3020' deploy/compose.yml; then
  echo "compose must bind the API port to loopback; web reaches it over the service network" >&2
  exit 1
fi

echo "== secret scanning (lightweight) =="
# AWS documentation fixtures use access-key IDs ending in EXAMPLE (e.g. AKIAIOSFODNN7EXAMPLE).
secret_hits="$(grep -RIn --exclude-dir=target --exclude-dir=node_modules --exclude-dir=.git \
  --exclude='*.lock' --exclude=pnpm-lock.yaml \
  --exclude='security-audit.sh' --exclude='security-audit.ps1' \
  -e 'BEGIN RSA PRIVATE KEY' -e 'BEGIN OPENSSH PRIVATE KEY' -e 'BEGIN EC PRIVATE KEY' \
  -e 'BEGIN PRIVATE KEY' -e 'AKIA[0-9A-Z]\{16\}' \
  apps crates packages scripts deploy examples proto 2>/dev/null \
  | grep -Ev 'AKIA[0-9A-Z]*EXAMPLE' || true)"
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
  set +e
  deny_adv_out="$(cargo deny check bans advisories 2>&1)"
  deny_adv_exit=$?
  set -e
  printf '%s\n' "$deny_adv_out"
  if [[ "$deny_adv_exit" -ne 0 ]]; then
    if printf '%s' "$deny_adv_out" | grep -Eqi 'failed to fetch advisory database|failed to clone|Transport handshake failed|operation timed out|Connection was reset|Empty reply from server|Could not connect to server|Couldn.?t connect|Recv failure'; then
      echo "cargo deny advisories: advisory DB unreachable (network); soft-skip this run" >&2
    else
      echo "cargo deny bans/advisories failed" >&2
      exit 1
    fi
  fi
else
  echo "cargo-deny not installed; install with: cargo install cargo-deny --locked" >&2
  echo "skipping cargo deny in this environment" >&2
fi

echo "== cargo audit =="
if cargo audit -V >/dev/null 2>&1; then
  set +e
  audit_out="$(cargo audit 2>&1)"
  audit_exit=$?
  set -e
  printf '%s\n' "$audit_out"
  if [[ "$audit_exit" -ne 0 ]]; then
    if printf '%s' "$audit_out" | grep -Eqi 'couldn.?t fetch advisory database|Transport handshake failed|operation timed out|Connection was reset|failed to fetch advisory database'; then
      echo "cargo audit could not refresh advisory DB (network); skipping vulnerability verdict this run" >&2
    else
      echo "cargo audit failed" >&2
      exit 1
    fi
  fi
else
  echo "cargo-audit not installed; install with: cargo install cargo-audit --locked" >&2
  echo "skipping cargo audit in this environment" >&2
fi

echo "== compose / profile isolation =="
cargo test -p forge-compose --quiet
dump="$(cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/api-minimal/profile.toml --check-profile)"
echo "$dump" | grep -Fq "forge.module.health"
if echo "$dump" | grep -Fq "forge.module.system"; then
  echo "api-minimal must not enable system" >&2
  exit 1
fi

echo "security-audit OK"
