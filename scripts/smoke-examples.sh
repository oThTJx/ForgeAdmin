#!/usr/bin/env bash
# Compile/run capability examples + template smoke (Plan 06 Task 6).
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== examples compile =="
cargo build -q -p minimal-kernel -p agent-cli -p jobs-cli -p forge-api -p admin-agent -p remote-extension-example

echo "== upgrade fixtures =="
cargo test -q -p forge-contracts --test upgrade_formats
cargo test -q -p forge-extension-api --test upgrade_manifest

echo "== template: minimal-api =="
cargo check --manifest-path templates/minimal-api/Cargo.toml -q
tree_out="$(cargo tree --manifest-path templates/minimal-api/Cargo.toml -e normal 2>/dev/null || cargo tree --manifest-path templates/minimal-api/Cargo.toml)"
for banned in forge-admin-runtime forge-agent forge-jobs forge-workflow; do
  if echo "$tree_out" | grep -q "$banned"; then
    echo "minimal-api must not depend on $banned" >&2
    exit 1
  fi
done

echo "== template: admin-app =="
cargo check --manifest-path templates/admin-app/Cargo.toml -q

echo "== template: worker-service =="
cargo check --manifest-path templates/worker-service/Cargo.toml -q
src="$(tr '\n' ' ' < templates/worker-service/src/main.rs)"
if echo "$src" | grep -Eq 'TcpListener|axum::Server|hyper::Server|\.listen\(|HttpServer'; then
  echo "worker-service must not start an HTTP server" >&2
  exit 1
fi
cargo run --manifest-path templates/worker-service/Cargo.toml -q -- >/tmp/worker-service.out
grep -q "worker claimed" /tmp/worker-service.out

echo "== example binaries smoke =="
cargo run -q -p minimal-kernel >/tmp/minimal-kernel.out
grep -q "running app=" /tmp/minimal-kernel.out
cargo run -q -p admin-agent >/tmp/admin-agent.out
grep -q "notes=" /tmp/admin-agent.out
cargo run -q -p remote-extension-example >/tmp/remote-extension.out
grep -q "remote extension" /tmp/remote-extension.out

echo "smoke-examples OK"
