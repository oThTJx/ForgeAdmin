#!/usr/bin/env bash
# Assert security-audit.sh fails closed when cargo deny/audit tools are missing.
set -euo pipefail
cd "$(dirname "$0")/.."

real_cargo="$(command -v cargo)"
stub="$(mktemp -d "${TMPDIR:-/tmp}/forge-sec-stub.XXXXXX")"
cleanup() { rm -rf "$stub"; }
trap cleanup EXIT

cat >"$stub/cargo" <<EOF
#!/bin/sh
if [ "\${1-}" = "deny" ] || [ "\${1-}" = "audit" ]; then
  echo "stub cargo-\${1}: not installed" >&2
  exit 127
fi
exec "$real_cargo" "\$@"
EOF
chmod +x "$stub/cargo"

export PATH="$stub:$PATH"

set +e
out="$(bash scripts/security-audit.sh 2>&1)"
code=$?
set -e

if [[ "$code" -eq 0 ]]; then
  echo "expected security-audit.sh to fail when cargo-deny/audit are missing" >&2
  printf '%s\n' "$out" >&2
  exit 1
fi

if ! printf '%s' "$out" | grep -Eqi 'cargo-deny not installed|install with: cargo install cargo-deny'; then
  echo "expected an explicit cargo-deny hard-fail message" >&2
  printf '%s\n' "$out" >&2
  exit 1
fi

echo "security-audit.self-test OK (missing tools → exit $code)"
