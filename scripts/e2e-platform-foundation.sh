#!/usr/bin/env bash
# End-to-end foundation acceptance runner (Plan 06 Task 9).
set -euo pipefail
cd "$(dirname "$0")/.."

run() {
  echo "== $* =="
}

run_ps_or_sh() {
  local ps1="$1"
  local sh="$2"
  if command -v pwsh >/dev/null 2>&1; then
    pwsh -NoProfile -File "$ps1"
  elif command -v powershell >/dev/null 2>&1; then
    powershell -NoProfile -File "$ps1"
  else
    bash "$sh"
  fi
}

run "canonical architecture"
run_ps_or_sh scripts/check-canonical-architecture.ps1 scripts/check-canonical-architecture.sh

run "supported versions"
run_ps_or_sh scripts/check-supported-versions.ps1 scripts/check-supported-versions.sh

run "security audit"
run_ps_or_sh scripts/security-audit.ps1 scripts/security-audit.sh

run "examples + templates"
run_ps_or_sh scripts/smoke-examples.ps1 scripts/smoke-examples.sh

run "admin platform smoke"
run_ps_or_sh scripts/smoke-admin-platform.ps1 scripts/smoke-admin-platform.sh

run "multi-instance reliability"
run_ps_or_sh scripts/check-multi-instance.ps1 scripts/check-multi-instance.sh

run "storage contracts"
cargo test -q -p forge-storage --test object
cargo test -q -p forge-storage-s3 --test s3

run "remote extension protocol"
cargo test -q -p forge-extension-remote

run "extension testkit"
cargo test -q -p forge-extension-testkit

run "agent/jobs/obs conformance"
cargo test -q -p forge-conformance --test jobs --test agent --test observability

run "forge-bench reliability"
cargo test -q -p forge-bench --test reliability

run "upgrade fixtures"
cargo test -q -p forge-contracts --test upgrade_formats
cargo test -q -p forge-extension-api --test upgrade_manifest

echo "e2e-platform-foundation OK"
