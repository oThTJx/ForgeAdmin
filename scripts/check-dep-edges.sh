#!/usr/bin/env bash
# ADR-001 / ADR-021 / ADR-030: dependency-edge gate.
#
# The canonical engine is scripts/check-dep-edges.ps1; its layers, allowed-edge
# partial order and allowlist live in scripts/dep-edges.rules.json. This twin
# runs that same engine (passing its arguments through), so the two cannot
# drift: there is no second rule set to keep in sync.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f scripts/dep-edges.rules.json ]; then
  echo "missing scripts/dep-edges.rules.json (shared dependency-edge rules)" >&2
  exit 1
fi

if command -v pwsh >/dev/null 2>&1; then
  exec pwsh -NoProfile -File scripts/check-dep-edges.ps1 "$@"
elif command -v powershell >/dev/null 2>&1; then
  exec powershell -NoProfile -File scripts/check-dep-edges.ps1 "$@"
fi
echo "PowerShell required for check-dep-edges (use scripts/check-dep-edges.ps1 with scripts/dep-edges.rules.json)" >&2
exit 1