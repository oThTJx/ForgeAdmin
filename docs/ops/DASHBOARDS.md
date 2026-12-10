# Observability dashboards and alerts

Scrape `GET /metrics` with header/query token `FORGE_METRICS_TOKEN` (required off
loopback). Pair runbooks: [`RUNBOOKS.md`](RUNBOOKS.md).

## Core series

| Metric | Type | Use |
|--------|------|-----|
| `forge_process_uptime_seconds` | gauge | Process age |
| `forge_http_requests_in_flight` | gauge | Saturation |
| `forge_http_requests_total{method,route,status}` | counter | RPS / errors by route |
| `forge_http_request_duration_seconds_*` | histogram | Latency SLOs |
| `forge_capability_calls_total{capability,decision}` | counter | Authz allow/deny |
| `forge_domain_failures_total{kind}` | counter | Domain failures (`login`, `delivery`, `job`, `webhook`) |
| `forge_domain_events_total{kind,outcome}` | counter | Job outcomes (`enqueued`/`scheduled`/`succeeded`/`failed`/`cancelled`/`denied`) and other bounded domain events |

## Suggested panels

1. **API health** — `/ready` up; in-flight; p95 latency on `/admin/*`
2. **Auth** — `status="401"` on `/auth/login` + `forge_domain_failures_total{kind="login"}`
3. **Jobs** — `forge_domain_events_total{kind="job",outcome="enqueued"}` rate; outcome split; dead-letter page; `kind="job"` failures
4. **Messaging** — campaign send; delivery failures `kind="delivery"`
5. **Payments** — webhook routes 4xx/5xx + `kind="webhook"`

## Alert thresholds (defaults)

| Alert | Condition | Severity |
|-------|-----------|----------|
| API not ready | `/ready` ≠ 200 for 2m | critical |
| Error budget | 5xx rate > 1% of RPS for 10m on `/admin/*` | high |
| Login brute force | `kind="login"` +5 /min sustained 5m | medium |
| Job stuck | Dead letters > 0 for 15m **or** backlog pending > 100 for 10m | high |
| Delivery fail | `kind="delivery"` +10 /5m | high |
| Webhook reject | `kind="webhook"` +20 /5m (after deploy noise) | high |
| Worker dead | Probe file mtime age > idle+30s (`FORGE_WORKER_PROBE_PATH`) | critical |
| Object store | `/ready` `checks.object_store=false` for 2m | critical |

Tune per environment; never silence `/ready` fail-closed.

## Worker (no HTTP)

Scraped via host agent reading `FORGE_WORKER_PROBE_PATH` (JSON `{"ok":true,"ts":…}`).
Do not open a second metrics listener on the worker role.
