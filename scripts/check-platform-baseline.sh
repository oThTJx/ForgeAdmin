#!/usr/bin/env bash
# Verify the platform refactor baseline document exists and has required sections.
set -euo pipefail
cd "$(dirname "$0")/.."

BASELINE="docs/superpowers/baselines/2026-12-01-platform-baseline.md"

if [[ ! -f "$BASELINE" ]]; then
  echo "FAIL: missing baseline document: $BASELINE" >&2
  exit 1
fi

missing=0
for heading in "Rust" "Frontend" "Security Baseline"; do
  if ! grep -Eq "^#+[[:space:]]*${heading}([[:space:]]|$)" "$BASELINE"; then
    echo "FAIL: baseline missing required heading: ${heading}" >&2
    missing=1
  fi
done

if [[ "$missing" -ne 0 ]]; then
  exit 1
fi

echo "OK: platform baseline present ($BASELINE)"
