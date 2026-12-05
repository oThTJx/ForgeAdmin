#!/usr/bin/env bash
# Plan 2 Task 9 strip matrix twin — prefer PowerShell script on Windows.
set -euo pipefail
cd "$(dirname "$0")/.."
if command -v pwsh >/dev/null 2>&1; then
  exec pwsh -NoProfile -File scripts/check-strip-matrix.ps1
elif command -v powershell >/dev/null 2>&1; then
  exec powershell -NoProfile -File scripts/check-strip-matrix.ps1
fi
echo "PowerShell required for check-strip-matrix (use scripts/check-strip-matrix.ps1)" >&2
exit 1
