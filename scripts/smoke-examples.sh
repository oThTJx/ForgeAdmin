#!/usr/bin/env bash
# Compile/run capability examples + profile smoke (ADR-021).
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== examples compile =="
cargo build -q -p minimal-kernel -p agent-cli -p jobs-cli -p forge-api -p admin-agent -p forge-api-minimal -p forge-worker

echo "== upgrade fixtures =="
cargo test -q -p forge-contracts --test upgrade_formats

echo "== profile: api-minimal =="
cargo check -p forge-api-minimal -q
tree="$(cargo tree -p forge-api-minimal 2>&1 || true)"
for banned in forge-admin-runtime forge-agent forge-jobs forge-workflow; do
  if echo "$tree" | grep -Fq "$banned"; then
    echo "api-minimal must not depend on $banned" >&2
    exit 1
  fi
done
cargo run -q -p forge-api-minimal | tee /tmp/api-minimal.out
grep -q "api-minimal ready" /tmp/api-minimal.out

echo "== profile: worker =="
cargo check -p forge-worker -q
if grep -Eq 'TcpListener|axum::Server|hyper::Server|\.listen\(|HttpServer' apps/worker/src/main.rs; then
  echo "worker must not start an HTTP server" >&2
  exit 1
fi
cargo run -q -p forge-worker | tee /tmp/worker.out
grep -q "worker claimed" /tmp/worker.out

echo "== example binaries smoke =="
cargo run -q -p minimal-kernel | tee /tmp/minimal-kernel.out
grep -q "running app=" /tmp/minimal-kernel.out
cargo run -q -p admin-agent | tee /tmp/admin-agent.out
grep -q "notes=" /tmp/admin-agent.out

echo "smoke-examples OK"
