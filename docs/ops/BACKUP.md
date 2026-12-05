# Backup and Retention

## Agent runs (Plan 5 / feature `agent-run`)

When `[agent.runs]` is enabled and the host is built with `agent-run`:

| Object | Default retention | Notes |
|--------|-------------------|--------|
| Succeeded / Cancelled runs | 30 days | Purged with tenant-scoped artifacts under `run/{tenant}/{run_id}/…` |
| Failed runs | 90 days | Step checkpoints / traces kept for debugging; then purged |
| Artifacts | Follow object-store policy | Cross-tenant reads remain forbidden |

Retention job: `ops::run_retention_once` (in-process) or a scheduled worker calling the same policy against Postgres `agent_run` / `agent_run_step`.

## Database

Follow the platform Postgres backup cadence in your environment runbook. Run tables (`agent_run`, `agent_run_step`) are absent when the feature is off — no empty stubs in the 0.1.x binary.

## Eval evidence

Golden case-analysis fixtures live under `scripts/agent-eval/case-analysis/`. CI validates them with:

```bash
node scripts/agent-eval/run-agent-eval.mjs --dry-run
```
