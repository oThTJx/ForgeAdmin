#!/usr/bin/env bash
# Smoke: release API image resolves embedded profile without the source tree.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if ! command -v docker >/dev/null 2>&1; then
  echo "docker not found; skipping check-admin-image" >&2
  exit 0
fi

IMAGE="${FORGE_ADMIN_IMAGE_TAG:-forge-admin:check-profile}"
echo "== docker build $IMAGE =="
docker build -f deploy/Dockerfile.api -t "$IMAGE" .

echo "== docker run --check-profile =="
out="$(docker run --rm --entrypoint forge-admin "$IMAGE" --check-profile)"
echo "$out"
echo "$out" | grep -q 'profile: admin'
echo "$out" | grep -q 'forge.module.system'
echo "check-admin-image: ok"
