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

PLUGINS=(forge-plugin-api forge-plugin-system forge-plugin-task forge-plugin-storage forge-plugin-orders forge-plugin-crm forge-admin-server)
APPS=(forge-admin-server forge-plugin-orders forge-plugin-crm agent-cli jobs-cli minimal-kernel forge-api golden-path)
CAPABILITY=(forge-web forge-web-axum forge-config forge-admin-runtime forge-agent forge-auth forge-data forge-data-postgres forge-jobs forge-obs)
ADAPTERS=(forge-web-axum forge-data-postgres)
DB_DRIVERS=(sqlx redis diesel sea-orm tokio-postgres postgres mysql rusqlite)
UI_FRAMEWORKS=(leptos yew dioxus egui iced tauri)

violations=()
while IFS= read -r line; do
  [[ -n "$line" ]] && violations+=("$line")
done < <(
  check_banned forge-contracts "${CAPABILITY[@]}" "${ADAPTERS[@]}" "${PLUGINS[@]}" "${APPS[@]}" "${DB_DRIVERS[@]}" "${UI_FRAMEWORKS[@]}" forge-testkit
  check_banned forge-kernel "${CAPABILITY[@]}" "${ADAPTERS[@]}" "${PLUGINS[@]}" "${APPS[@]}" forge-contracts forge-testkit
  check_banned forge-web forge-admin-runtime forge-agent forge-jobs forge-obs "${PLUGINS[@]}"
  check_banned forge-config forge-web forge-web-axum forge-admin-runtime forge-agent forge-jobs forge-obs forge-auth forge-data forge-data-postgres "${PLUGINS[@]}" "${APPS[@]}"
  check_banned forge-data forge-web forge-web-axum forge-admin-runtime forge-agent forge-jobs forge-data-postgres forge-obs "${PLUGINS[@]}"
  check_banned forge-data-postgres forge-web forge-web-axum forge-admin-runtime forge-agent forge-jobs forge-auth forge-obs "${PLUGINS[@]}"
  check_banned forge-agent forge-web forge-web-axum forge-admin-runtime forge-jobs forge-obs "${PLUGINS[@]}"
  check_banned forge-jobs forge-web forge-web-axum forge-admin-runtime forge-agent forge-obs "${PLUGINS[@]}"
  check_banned forge-obs forge-web forge-web-axum forge-admin-runtime forge-agent forge-jobs forge-auth forge-data forge-data-postgres "${PLUGINS[@]}"
  check_banned forge-auth forge-admin-runtime forge-agent forge-jobs forge-obs "${PLUGINS[@]}"
  check_banned forge-admin-runtime "${PLUGINS[@]}"
  # Plan 03: also ban forge-admin-runtime / forge-web once Admin specs live in contracts.
  check_banned forge-plugin-api forge-data forge-data-postgres forge-jobs forge-agent forge-obs forge-config forge-plugin-system forge-plugin-task forge-plugin-storage forge-plugin-orders forge-plugin-crm forge-admin-server "${APPS[@]}"
  check_banned forge-plugin-system forge-plugin-orders forge-plugin-crm forge-plugin-task forge-plugin-storage forge-admin-server
  check_banned forge-plugin-task forge-plugin-orders forge-plugin-crm forge-plugin-system forge-plugin-storage forge-admin-server
  check_banned forge-plugin-storage forge-plugin-orders forge-plugin-crm forge-plugin-system forge-plugin-task forge-admin-server
  check_banned forge-plugin-orders forge-plugin-system forge-plugin-task forge-plugin-storage forge-plugin-crm forge-admin-server
  check_banned forge-plugin-crm forge-plugin-system forge-plugin-task forge-plugin-storage forge-plugin-orders forge-admin-server
  check_banned agent-cli forge-web forge-web-axum forge-admin-runtime forge-jobs "${PLUGINS[@]}"
  check_banned jobs-cli forge-web forge-web-axum forge-admin-runtime forge-agent "${PLUGINS[@]}"
  check_banned minimal-kernel forge-web forge-web-axum forge-admin-runtime forge-agent forge-auth forge-data forge-data-postgres forge-jobs "${PLUGINS[@]}"
  check_banned forge-api forge-web forge-web-axum forge-auth forge-data forge-admin-runtime forge-agent forge-jobs forge-data-postgres "${PLUGINS[@]}"
)

if ((${#violations[@]} > 0)); then
  echo "ADR-001 dependency edge violations:" >&2
  printf '  %s\n' "${violations[@]}" >&2
  exit 1
fi

echo "ADR-001 dependency edges OK (${#PKGS[@]} local packages)."
