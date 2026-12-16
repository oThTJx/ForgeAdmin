---
audience: operator
status: active
title: Workflow / Temporal ops
---

# Workflow / Temporal ops

Forge keeps an **engine-neutral** workflow contract (`forge-contracts::workflow` +
`forge-workflow`). Temporal is an **adapter**, not an embedded History UI
(see `docs/STANDARDS.md` §0 and the hard rules in `AGENTS.md`).

## What ships

| Piece | Role |
|-------|------|
| `forge-workflow` | In-process / memory engine for CI and local runs |
| `forge-workflow-temporal` | Maps start / signal / cancel / schedule_activity onto a `TemporalClient` |
| `FailClosedTemporalClient` | Production default until a real Temporal SDK client is wired |
| `RecordingTemporalClient` | Tests only — never host-wire as “success” |
| Agent runs (`agent-run`) | Durable steps as activities; workflow owns transitions; store is a projection |

## Human / ops tasks (pattern)

1. Model long-running work as a Capability or Run step with idempotency keys —
   not as ad-hoc HTTP retries.
2. Suspend for human review via agent-run review resume (or a Temporal signal
   once the SDK client is live); do not poll Admin CRUD as a workflow engine.
3. Compensations belong to the workflow definition; Modules expose Commands the
   activities invoke under the same `ModuleContext` / policy / audit path.

## Host checklist

```text
feature agent-run (+ optional temporal feature flags)
  → bind WorkflowEngine (memory | temporal adapter)
  → FailClosedTemporalClient unless TEMPORAL_* + SDK client configured
  → never ship Temporal History embed or a second DAG runtime
```

## Local vs production

- **CI / smoke:** memory engine + `RecordingTemporalClient` in unit tests only.
- **Production:** real Temporal cluster + SDK client implementing `TemporalClient`;
  fail closed on missing config.
- **Retention:** agent run / artifact policy in [`BACKUP.md`](BACKUP.md).
