---
audience: operator
status: active
title: Observability dashboards and alerts
---

# Observability dashboards and alerts

Scrape `GET /metrics` with `Authorization: Bearer $FORGE_METRICS_TOKEN` (required
off loopback). Query-string credentials are intentionally not accepted. Pair runbooks: [`RUNBOOKS.md`](RUNBOOKS.md).

## Core series

| Metric | Type | Use |
|--------|------|-----|
| `forge_process_uptime_seconds` | gauge | Process age |
| `forge_http_requests_in_flight` | gauge | Saturation |
| `forge_http_requests_total{method,route,status}` | counter | RPS / errors by route |
| `forge_http_request_duration_seconds_*` | histogram | Latency SLOs |
| `forge_capability_calls_total{capability,decision}` | counter | Authz allow/deny |
| `forge_domain_failures_total{kind}` | counter | Domain failures (`login`, `delivery`, `job`, `webhook`) |
| `forge_domain_events_total{kind,outcome}` | counter | Job outcomes (`enqueued`/`succeeded`/`failed`/`cancelled`/`denied`/`dead_lettered`/`lease_lost`) and schedule events (`fired`/`misfire_skipped`/`error`) |
| `forge_jobs_enqueued_total{job}` | counter | Jobs accepted onto the queue (bounded `job` label) |
| `forge_jobs_started_total{job}` | counter | Job deliveries started (bounded `job` label) |
| `forge_jobs_finished_total{job,outcome}` | counter | Job deliveries finished |
| `forge_jobs_duration_seconds_*` | histogram | Handler duration by `job` |
| `forge_jobs_backlog{state}` | gauge | `pending` / `running` / `delayed` / `dead` depth |
| `forge_jobs_oldest_pending_seconds` | gauge | Age of oldest due pending job |
| `forge_jobs_schedule_lag_seconds{schedule_id}` | gauge | Overdue seconds for known enabled schedules |
| `forge_assistant_turn_total{outcome}` | counter | Turns accepted (`accepted`, …) |
| `forge_assistant_ttft_seconds` | histogram | Time to first text delta |
| `forge_assistant_event_total{kind}` | counter | Durable event appends by kind |
| `forge_assistant_approval_wait_seconds` | histogram | Approval pending → decided |
| `forge_assistant_recovery_total{outcome}` | counter | Recovery resume outcomes (`resumed` / `failed`) |
| `forge_assistant_terminal_total{outcome}` | counter | Terminal commits (`done` / `cancelled` / `failed`) |
| `forge_assistant_terminal_duplicate_total` | counter | Duplicate terminal commits |
| `forge_assistant_cost_micros_total` | counter | Known model cost micros (unknown excluded) |

Labels are bounded enums only — never user, tenant, run id, or prompt text.

## Suggested panels

1. **API health** — `/ready` up; in-flight; p95 latency on `/admin/*`
2. **Auth** — `status="401"` on `/auth/login` + `forge_domain_failures_total{kind="login"}`
3. **Jobs** — `forge_domain_events_total{kind="job",outcome="enqueued"}` rate; outcome split incl. `dead_lettered` and `lease_lost`; `kind="job"` failures; dead-letter page
4. **Scheduler lag** — `forge_jobs_schedule_lag_seconds`; `kind="schedule",outcome="fired"` rate vs cron expectation; `misfire_skipped` and `error` rates; admin `scheduler_failures` table
5. **Messaging** — campaign send; delivery failures `kind="delivery"`
6. **Payments** — webhook routes 4xx/5xx + `kind="webhook"`; domain panels below
7. **Assistant** — turn outcomes; TTFT p50/p95; approval wait p95; recovery `failed` rate; terminal duplicates; cost micros / turn (see PromQL below)

### Payments panels

| Panel | PromQL / source |
|-------|-----------------|
| Create / reuse | `rate(forge_domain_events_total{kind="payment"}[5m])` by `outcome` (`created`, `idempotent_replay`, `active_attempt_reused`, `unknown`, `provider_error`, `expired`) |
| Callbacks | `rate(forge_domain_events_total{kind="payment_callback"}[5m])` by `outcome` (`accepted`, `rejected`, `duplicate`, `late_paid`, `verify_failed`) |
| Reconcile | `rate(forge_domain_events_total{kind="payment_reconcile"}[5m])` by `outcome` (`converged`, `expired`, `order_not_found`, `retry`) |
| Refunds | `rate(forge_domain_events_total{kind="payment_refund"}[5m])` by `outcome` |
| Settlement | `rate(forge_domain_events_total{kind="payment_settlement"}[5m])` by `outcome` (`applied`, `already_applied`, `retry`, `conflict`) |
| Rate limits | `rate(forge_domain_events_total{kind="payment_rate_limit",outcome="blocked"}[5m])` |
| Signature / decrypt failures (global) | `rate(forge_domain_failures_total{kind="webhook"}[5m])` and `rate(forge_domain_events_total{kind="payment_callback",outcome="verify_failed"}[5m])`; per-binding attribution is not available |
| Stuck inventory | Admin `GET /admin/payment-health` (`pending_over_35m`, `unknown_over_15m`, `refund_pending_over_30m`, `notifications_last_hour`) |

### Assistant PromQL (bounded labels)

```promql
sum by (outcome) (rate(forge_assistant_turn_total[5m]))
histogram_quantile(0.50, sum(rate(forge_assistant_ttft_seconds_bucket[10m])) by (le))
histogram_quantile(0.95, sum(rate(forge_assistant_ttft_seconds_bucket[10m])) by (le))
histogram_quantile(0.95, sum(rate(forge_assistant_approval_wait_seconds_bucket[15m])) by (le))
sum by (outcome) (rate(forge_assistant_recovery_total[15m]))
rate(forge_assistant_terminal_duplicate_total[15m])
sum(rate(forge_assistant_cost_micros_total[1h]))
  / clamp_min(sum(rate(forge_assistant_terminal_total[1h])), 1)
```

Cost is per known invocation only: unknown cost is **excluded**, never recorded as zero.
Aggregate by outcome/kind only — do not invent a tenant label.

## Alert thresholds (defaults)

| Alert | Condition | Severity |
|-------|-----------|----------|
| API not ready | `/ready` ≠ 200 for 2m | critical |
| Error budget | 5xx rate > 1% of RPS for 10m on `/admin/*` | high |
| Login brute force | `kind="login"` +5 /min sustained 5m | medium |
| Job stuck | Dead letters > 0 for 15m **or** backlog pending > 100 for 10m **or** `forge_jobs_oldest_pending_seconds > 300` for 10m | high |
| Delivery cap | `kind="job",outcome="dead_lettered"` increases | high |
| Lease lost | `kind="job",outcome="lease_lost"` increases | medium |
| Scheduler lag | `kind="schedule",outcome="error"` > 0 for 10m, or no `fired` when due schedules exist | high |
| Delivery fail | `kind="delivery"` +10 /5m | high |
| Webhook reject | `kind="webhook"` +20 /5m (after deploy noise) | high |
| Webhook verify burst | `payment_callback/verify_failed` +60 /min sustained 5m (global; correlate with binding logs) | high |
| Payment settlement conflict | `kind="payment_settlement",outcome="conflict"` > 0 for 5m | high |
| Payment rate limited | `kind="payment_rate_limit",outcome="blocked"` +50 /5m | medium |
| Stuck payments | `/admin/payment-health` pending/unknown/refund pending > 0 for 15m | high |
| Worker dead | Probe file mtime age > idle+30s (`FORGE_WORKER_PROBE_PATH`) | critical |
| Object store | `/ready` `checks.object_store=false` for 2m | critical |
| Assistant TTFT | `forge_assistant_ttft_seconds` p95 > 2s for 10m | high |
| Assistant duplicate terminal | `forge_assistant_terminal_duplicate_total` increases (> 0 rate) | high |
| Assistant recovery fail | `failed` / (`resumed`+`failed`) on `forge_assistant_recovery_total` > 1% for 15m | high |
| Assistant approval wait | `forge_assistant_approval_wait_seconds` p95 > 5s for 15m | medium |
| Assistant route quiet | HTTP traffic on assistant routes but no `forge_assistant_turn_total` for 10m | medium |

Tune per environment; never silence `/ready` fail-closed.

## Worker (no HTTP)

Scraped via host agent reading `FORGE_WORKER_PROBE_PATH` (JSON `{"ok":true,"ts":…}`).
Do not open a second metrics listener on the worker role.
