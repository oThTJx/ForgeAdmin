#!/usr/bin/env bash
# Compare forge-admin --list-modules output against expected ids per feature set.
set -euo pipefail

list_modules() {
  cargo run -q -p forge-admin-server --bin forge-admin "$@" -- --list-modules | sed '/^$/d' | sort
}

assert_same() {
  local label="$1"
  shift
  local expected="$1"
  shift
  local actual
  actual="$(list_modules "$@")"
  if [[ "$actual" != "$expected" ]]; then
    echo "$label mismatch" >&2
    echo "expected:" >&2
    echo "$expected" >&2
    echo "actual:" >&2
    echo "$actual" >&2
    exit 1
  fi
  echo "OK $label"
}

core="$(printf '%s\n' \
  forge.module.storage \
  forge.module.system \
  forge.module.task | sort)"

assert_same "no-default-features" "$core" --no-default-features

assert_same "profile-health" \
  "$(printf '%s\n' $core forge.module.health | sort)" \
  --no-default-features --features profile-health

assert_same "profile-worker" \
  "$(printf '%s\n' $core forge.module.worker | sort)" \
  --no-default-features --features profile-worker

assert_same "orders" \
  "$(printf '%s\n' $core forge.module.orders | sort)" \
  --no-default-features --features orders

all="$(printf '%s\n' \
  $core \
  forge.module.crm \
  forge.module.health \
  forge.module.orders \
  forge.module.worker | sort)"
assert_same "all-features" "$all" --all-features

echo "registry matrix passed"
