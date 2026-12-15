#!/usr/bin/env bash
# Compare forge-admin --list-modules output against expected ids per feature set.
# Keep in sync with modules.toml + apps/forge-admin/server/Cargo.toml features.
set -euo pipefail

list_modules() {
  # Keep only forge.module.* lines (drop rustc/cargo warning noise on stdout).
  cargo run -q -p forge-admin-server --bin forge-admin "$@" -- --list-modules 2>/dev/null \
    | sed '/^$/d' \
    | grep -E '^forge\.module\.' \
    | sort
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
  forge.module.integrations \
  forge.module.messaging \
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

assert_same "crm" \
  "$(printf '%s\n' $core forge.module.crm | sort)" \
  --no-default-features --features crm

assert_same "member" \
  "$(printf '%s\n' $core forge.module.member | sort)" \
  --no-default-features --features member

assert_same "module-distribution" \
  "$(printf '%s\n' $core forge.module.distribution | sort)" \
  --no-default-features --features module-distribution

assert_same "module-mall" \
  "$(printf '%s\n' $core forge.module.mall | sort)" \
  --no-default-features --features module-mall

assert_same "module-case-analysis" \
  "$(printf '%s\n' $core forge.module.case_analysis | sort)" \
  --no-default-features --features module-case-analysis

assert_same "module-ai" \
  "$(printf '%s\n' $core forge.module.ai | sort)" \
  --no-default-features --features module-ai

assert_same "module-assistant" \
  "$(printf '%s\n' $core forge.module.ai forge.module.assistant | sort)" \
  --no-default-features --features module-assistant

all="$(printf '%s\n' \
  $core \
  forge.module.ai \
  forge.module.assistant \
  forge.module.case_analysis \
  forge.module.cms \
  forge.module.crm \
  forge.module.distribution \
  forge.module.health \
  forge.module.mall \
  forge.module.member \
  forge.module.payment \
  forge.module.worker | sort)"
assert_same "all-features" "$all" --all-features

echo "registry matrix passed"
