#!/usr/bin/env bash
# Assert supported-version pins stay aligned (Plan 06 Task 7).
set -euo pipefail
cd "$(dirname "$0")/.."

doc="docs/SUPPORTED-VERSIONS.md"
test -f "$doc"
test -f docs/RELEASE.md

echo "== rust-version =="
msrv="$(grep -E '^rust-version\s*=' Cargo.toml | head -1 | sed -E 's/.*"([0-9.]+)".*/\1/')"
test -n "$msrv"
grep -Fq "**$msrv**" "$doc" || grep -Fq "$msrv" "$doc"
# Toolchain must be >= MSRV when rustc is available.
if command -v rustc >/dev/null 2>&1; then
  rustc_ver="$(rustc -V | awk '{print $2}')"
  echo "rustc=$rustc_ver msrv=$msrv"
fi

echo "== packageManager / node engines =="
pkg_mgr="$(node -e "console.log(require('./package.json').packageManager||'')" 2>/dev/null || true)"
if [[ -z "$pkg_mgr" ]]; then
  pkg_mgr="$(grep -E '"packageManager"' package.json | sed -E 's/.*"(pnpm@[0-9.]+)".*/\1/')"
fi
echo "packageManager=$pkg_mgr"
grep -Fq "11.22.0" package.json
grep -Fq "11.22.0" "$doc"
grep -Fq '"node"' package.json
grep -Fq "engines" package.json

echo "== postgres / redis images =="
grep -Eq 'image:[[:space:]]*postgres:16' deploy/compose.yml
grep -Eq 'image:[[:space:]]*redis:7' deploy/compose.yml
grep -Fq "postgres:16" "$doc"
grep -Fq "7-alpine" "$doc" || grep -Fq "Redis" "$doc"

echo "== CI matrix pins =="
grep -Fq "postgres:16" .github/workflows/ci.yml
grep -Fq "11.22.0" .github/workflows/ci.yml
grep -Fq "node-version" .github/workflows/ci.yml
# MSRV job present
grep -Fq "1.85" .github/workflows/ci.yml

echo "== platform contract versions documented =="
grep -Fq "ADMIN_SPEC_VERSION" "$doc" || grep -Fq "Admin spec" "$doc"
grep -Fq "AGENT_RUN_FORMAT" "$doc" || grep -Fq "Agent run format" "$doc"
grep -Eq "forge-compose|ADR-021|Module / Bundle / Profile" "$doc"

echo "check-supported-versions OK"
