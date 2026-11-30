#!/usr/bin/env bash
# ADR-001: forbid Kernel→Capability and cross-capability cycles.
# Usage: bash scripts/check-dep-edges.sh
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v jq >/dev/null 2>&1; then
  echo "jq is required for ADR-001 edge check" >&2
  exit 1
fi

meta="$(cargo metadata --format-version 1 --no-deps)"

# package -> space-separated hard deps
declare -A PKGS
while IFS=$'\t' read -r name deps; do
  PKGS["$name"]="$deps"
done < <(
  echo "$meta" | jq -r '
    .packages[]
    | select(.source == null)
    | [
        .name,
        (
          [.dependencies[]
            | select(.optional == false)
            | select(.kind != "dev")
            | select(.kind != "build")
            | .name
          ] | join(" ")
        )
      ]
    | @tsv
  '
)

check_banned() {
  local pkg="$1"
  shift
  local banned actual
  actual="${PKGS[$pkg]:-}"
  [[ -z "$actual" && -z "${PKGS[$pkg]+x}" ]] && return 0
  for banned in "$@"; do
    for dep in $actual; do
      if [[ "$dep" == "$banned" ]]; then
        echo "$pkg → $banned"
      fi
    done
  done
}

violations=()
while IFS= read -r line; do
  [[ -n "$line" ]] && violations+=("$line")
done < <(
  check_banned forge-core forge-web forge-web-axum forge-admin forge-agent forge-auth forge-data forge-data-postgres forge-jobs forge-obs
  check_banned forge-di forge-web forge-web-axum forge-admin forge-agent forge-auth forge-data forge-data-postgres forge-jobs forge-obs
  check_banned forge-lifecycle forge-web forge-web-axum forge-admin forge-agent forge-auth forge-data forge-data-postgres forge-jobs forge-obs
  check_banned forge-module forge-web forge-web-axum forge-admin forge-agent forge-auth forge-data forge-data-postgres forge-jobs forge-obs
  check_banned forge-config forge-web forge-web-axum forge-admin forge-agent forge-auth forge-data forge-data-postgres forge-jobs forge-obs
  check_banned forge-context forge-web forge-web-axum forge-admin forge-agent forge-auth forge-data forge-data-postgres forge-jobs forge-obs
  check_banned forge-web forge-admin forge-agent forge-jobs forge-obs
  check_banned forge-data forge-web forge-web-axum forge-admin forge-agent forge-jobs forge-data-postgres forge-obs
  check_banned forge-data-postgres forge-web forge-web-axum forge-admin forge-agent forge-jobs forge-auth forge-obs
  check_banned forge-agent forge-web forge-web-axum forge-admin forge-jobs forge-obs
  check_banned forge-jobs forge-web forge-web-axum forge-admin forge-agent forge-obs
  check_banned forge-obs forge-web forge-web-axum forge-admin forge-agent forge-jobs forge-auth forge-data forge-data-postgres
  check_banned forge-auth forge-admin forge-agent forge-jobs forge-obs
  check_banned agent-cli forge-web forge-web-axum forge-admin forge-jobs
  check_banned jobs-cli forge-web forge-web-axum forge-admin forge-agent
  check_banned minimal-kernel forge-web forge-web-axum forge-admin forge-agent forge-auth forge-data forge-data-postgres forge-jobs
  check_banned basic-api forge-admin forge-agent forge-jobs forge-data-postgres
  check_banned forge-api forge-web forge-web-axum forge-auth forge-data forge-admin forge-agent forge-jobs forge-data-postgres
)

if ((${#violations[@]} > 0)); then
  echo "ADR-001 dependency edge violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "Checking forge-auth / forge-admin --no-default-features..."
cargo tree -p forge-auth --no-default-features --depth 1 >/dev/null
if cargo tree -p forge-auth --no-default-features --prefix none | grep -E '^forge-web$' >/dev/null; then
  echo "forge-auth --no-default-features still pulls forge-web" >&2
  exit 1
fi
cargo tree -p forge-admin --no-default-features --depth 1 >/dev/null
if cargo tree -p forge-admin --no-default-features --prefix none | grep -E '^forge-web$' >/dev/null; then
  echo "forge-admin --no-default-features still pulls forge-web" >&2
  exit 1
fi

echo "ADR-001 dependency edges OK (${#PKGS[@]} workspace packages checked)."
