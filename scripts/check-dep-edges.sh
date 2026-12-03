#!/usr/bin/env bash
# ADR-001 / ADR-021: forbid Kernel→Module cycles and Extension* revival.
# Prefer scripts/check-dep-edges.ps1 on Windows; this twin mirrors its bans.
set -euo pipefail
cd "$(dirname "$0")/.."
if command -v pwsh >/dev/null 2>&1; then
  exec pwsh -NoProfile -File scripts/check-dep-edges.ps1
elif command -v powershell >/dev/null 2>&1; then
  exec powershell -NoProfile -File scripts/check-dep-edges.ps1
fi
echo "PowerShell required for check-dep-edges (use scripts/check-dep-edges.ps1)" >&2
exit 1
