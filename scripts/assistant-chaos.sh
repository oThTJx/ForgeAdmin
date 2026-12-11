#!/usr/bin/env bash
# Assistant chaos harness (Plan D Task D3). Destructive only with FORGE_CHAOS_ALLOW=1.
# Full mode is a bounded scaffold: validates gates and prints the planned window;
# it does not inject provider faults or kill workers yet.
set -euo pipefail
cd "$(dirname "$0")/.."

DRY_RUN=0
MODE=""
PROFILE="worker"
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --kill-worker) MODE="kill-worker" ;;
    --provider-500) MODE="provider-500" ;;
    --provider-timeout) MODE="provider-timeout" ;;
    --approval-storm) MODE="approval-storm" ;;
    --profile=*) PROFILE="${arg#*=}" ;;
  esac
done

if [[ -z "$MODE" ]]; then
  MODE="provider-500"
fi

echo "== assistant-chaos plan =="
echo "mode=$MODE profile=$PROFILE"

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "assistant-chaos dry-run OK (no process killed; no DB touched; no faults injected)"
  exit 0
fi

if [[ "${FORGE_CHAOS_ALLOW:-}" != "1" ]]; then
  echo "refusing chaos run: set FORGE_CHAOS_ALLOW=1 and target a dedicated profile/DB" >&2
  exit 2
fi

case "$PROFILE" in
  worker|chaos|assistant-chaos) ;;
  *)
    echo "refusing profile='$PROFILE' (allowed: worker|chaos|assistant-chaos)" >&2
    exit 2
    ;;
esac

echo "chaos window planned mode=$MODE profile=$PROFILE"
echo "scaffold: no faults injected; no PIDs killed; no DB mutated"
echo "recovery series to watch when injection lands: forge_assistant_recovery_total"
echo "assistant-chaos scaffold OK (gates only; fault injection not implemented)"
