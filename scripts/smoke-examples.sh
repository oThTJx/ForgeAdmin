#!/usr/bin/env bash
# Compile/run capability examples + profile smoke (ADR-021).
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== examples compile =="
cargo build -q -p minimal-kernel -p agent-cli -p jobs-cli -p forge-api -p admin-agent -p forge-admin-server

echo "== upgrade fixtures =="
cargo test -q -p forge-contracts --test upgrade_formats

echo "== profile: api-minimal (check-profile) =="
out="$(cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/api-minimal/profile.toml --check-profile)"
echo "$out" | grep -Fq "forge.module.health"
! echo "$out" | grep -Fq "forge.module.system"

echo "== profile: worker (check-profile) =="
out="$(cargo run -q -p forge-admin-server --bin forge-admin -- --profile apps/worker/profile.toml --role worker --check-profile)"
echo "$out" | grep -Fq "forge.module.worker"
! echo "$out" | grep -Fq "forge.module.system"

echo "== example binaries smoke =="
cargo run -q -p minimal-kernel | tee /tmp/minimal-kernel.out
grep -q "running app=" /tmp/minimal-kernel.out
cargo run -q -p admin-agent | tee /tmp/admin-agent.out
grep -q "notes=" /tmp/admin-agent.out

echo "smoke-examples OK"
