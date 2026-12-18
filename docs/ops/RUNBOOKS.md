---
audience: operator
status: active
title: Operations runbooks
---

# Operations runbooks

Symptom → diagnose → remediate → verify. Pair with [`DASHBOARDS.md`](DASHBOARDS.md)
for scrape targets and alert thresholds. Health probes: `GET /health` (liveness),
`GET /ready` (DB + object-store + job-queue checks), `GET /metrics` (token).

## Jobs

| | |
|--|--|
| **Symptom** | Backlog grows; dead letters; schedules miss fires; job failed / stuck |
| **Diagnose** | Admin → 任务 → Runs tab or `GET /admin/jobs/runs?job_id=&name=&status=` (inspect `error`, `delivery`, `lease_lost`, `duration_ms`, `worker_id`); backlog / scheduler failures / dead letters; `forge_jobs_oldest_pending_seconds` and `forge_jobs_schedule_lag_seconds`; `forge_domain_events_total{kind="job"}` / `{kind="schedule"}`; worker logs (`job_id`, `name`, `attempt`, `deliveries`); `/ready` `checks.job_queue` |
| **Remediate** | Requeue dead letter only after fixing the handler; `lease_lost` means another worker reclaimed the job — do not retry the old claim; fix handler permission; restart `--role worker`; purge only after root-cause. A scheduler enqueue failure releases its claim and keeps `next_fire_at`, so the same fire retries; repeated `claim failed` means the DB or schedule lease is unhealthy, not the cron expression |
| **Verify** | Enqueue `demo.echo`; Runs tab shows `succeeded`; scheduler failures stop growing; dead-letter count drops; oldest-pending gauge returns near zero |

### Claim and schedule semantics

- `dequeue` returns a `ClaimedJob` with a `lease_token`. `complete`, `renew`, and
  `abandon` must use that token; a stale token answers `lease_lost` and must not
  be treated as success.
- `max_deliveries` defaults to `max_attempts + 2`. A job over the cap is
  dead-lettered before its handler runs; inspect `deliveries` in the worker log.
- A schedule fires from persisted `next_fire_at`. `catch_up_once` fires one
  overdue occurrence; `skip` advances without firing. An enqueue failure keeps
  `next_fire_at` unchanged so the next tick retries; only a successful enqueue
  advances it.

## Campaigns / messaging

| | |
|--|--|
| **Symptom** | Send stuck in `sending`; deliveries `failed`; inbox empty |
| **Diagnose** | Campaign detail + deliveries CSV; channel driver logs; consent/suppression list |
| **Remediate** | Cancel stuck campaign; fix SMTP/SMS vault; remove false suppression; redrive failed deliveries |
| **Verify** | Preview → send with idempotency key; delivery status `sent`; inbox row for self |

## Files / object store

| | |
|--|--|
| **Symptom** | Upload 413/timeout; download 404; reaper does nothing |
| **Diagnose** | `/ready` `checks.object_store`; active provider in File storage; local root or S3 bucket identity; quota; audit `storage.files` |
| **Remediate** | Free disk / raise quota; restore missing objects after DB restore ([BACKUP.md](BACKUP.md)); run reaper with `storage.delete` |
| **Verify** | Upload tiny file; download; delete; `/ready` still green |

## Integrations (vault / HotSwap)

| | |
|--|--|
| **Symptom** | Provider test fails; HotSwap not applied; SMS/mail silent |
| **Diagnose** | 系统 → 基础设施; vault pepper; provider status; audit |
| **Remediate** | Re-enter secrets; rotate; disable bad provider; confirm `FORGE_*_DRY_RUN` off in prod |
| **Verify** | Provider **Test** succeeds; send probe message |

## AI (gateway / assistant / runs)

| | |
|--|--|
| **Symptom** | Assistant empty/SSRF deny; runs stuck `WaitingReview`; KB rebuild fails |
| **Diagnose** | AI routing page; run detail steps; KB status; outbound allow-list; [`DASHBOARDS.md`](DASHBOARDS.md) Assistant series |
| **Remediate** | Fix model/provider; approve/reject run; rebuild KB index path; enable feature + Module |
| **Verify** | Chat turn; start `case.analysis` (Proof) when Module on; KB search returns citations |

### Assistant TTFT high

| | |
|--|--|
| **Symptom** | Alert on `forge_assistant_ttft_seconds` p95 (threshold: DASHBOARDS) |
| **Diagnose** | Compare provider attempt latency on AI Usage; check `forge_assistant_event_total{kind="text_delta"}` rate vs turns; rule out intentional long tools before first delta |
| **Remediate** | Fail over route target; raise admission only if denials dominate; do not restart the host as the first step |
| **Verify** | TTFT p95 returns under its threshold; a probe turn shows first delta without `ModelInterrupted` |

### Assistant duplicate terminal

| | |
|--|--|
| **Symptom** | Alert: `forge_assistant_terminal_duplicate_total` increases |
| **Diagnose** | Correlate with recovery resumes (`forge_assistant_recovery_total`); inspect run event log for two `RunFinished`/`RunCancelled`/`RunFailed` |
| **Remediate** | Stop duplicate wake owners; confirm fencing token on lease; do not manually append a second terminal |
| **Verify** | Duplicate counter flat; one terminal event per run id |

### Assistant recovery failure

| | |
|--|--|
| **Symptom** | Alert on `forge_assistant_recovery_total` failed rate (threshold: DASHBOARDS) |
| **Diagnose** | Host recovery logs (`recovery resume skipped`); expired leases; PG connectivity |
| **Remediate** | Fix store errors; resume a single orphaned run via wake; escalate if fencing conflicts persist |
| **Verify** | `outcome="resumed"` dominates; stuck runs reach `forge_assistant_terminal_total` |

### Assistant approval wait high

| | |
|--|--|
| **Symptom** | Alert on `forge_assistant_approval_wait_seconds` p95 (threshold: DASHBOARDS) |
| **Diagnose** | Operator approval queue depth; wake/NOTIFY path; expire-on-decide TTL (`expires_at_unix`) |
| **Remediate** | Page on-call approvers; decide/reject stale approvals (expired decide returns Conflict); confirm wake listener is running |
| **Verify** | Approval wait p95 under its threshold; decided runs resume once |

### Assistant route quiet with HTTP traffic

| | |
|--|--|
| **Symptom** | Assistant HTTP routes have traffic but `forge_assistant_turn_total` is flat |
| **Diagnose** | Metrics install order; Module feature/profile enable; auth denials before accept |
| **Remediate** | Confirm `install_metrics` before assistant initialize; enable `module-assistant`; fix 401/403 |
| **Verify** | A successful chat increments `forge_assistant_turn_total{outcome="accepted"}` |

### Run stuck awaiting_tools

| | |
|--|--|
| **Symptom** | Run status `AwaitingTools` / approved but never finishes |
| **Diagnose** | `list_resumable_runs` / recovery tick; `forge_assistant_recovery_total`; live lease holder; wake NOTIFY |
| **Remediate** | Expire stale lease; run recovery tick once (`recovery:<pid>:<run_id>` owner); do not start a second host on the same DB without fencing |
| **Verify** | Run reaches `forge_assistant_terminal_total{outcome="done"}`; tool handler ran once |

### Provider outage

| | |
|--|--|
| **Symptom** | Turns fail / TTFT climbs; provider 5xx/timeout |
| **Diagnose** | AI Usage attempts; route targets; admission denials; `forge_assistant_turn_total` vs HTTP 5xx |
| **Remediate** | Fail over deployment/target; keep approval queue intact; do not wipe run state |
| **Verify** | Probe turn completes; TTFT returns; no duplicate terminals |

### Recovery loop

| | |
|--|--|
| **Symptom** | Host repeatedly resumes the same run; `forge_assistant_recovery_total{outcome="failed"}` or duplicate terminals rise |
| **Diagnose** | Two wake owners; lease fencing conflict; terminal already committed |
| **Remediate** | Stop the extra owner; inspect one run's event log; resume only if non-terminal and unleased |
| **Verify** | Recovery rate falls; exactly one terminal event per run; drill: `scripts/assistant-recovery-drill.* --dry-run` |

## Payment webhooks

| | |
|--|--|
| **Symptom** | Orders not `paid`; webhook 401/409; duplicate settlement; settlement job missing after Paid |
| **Diagnose** | Payment operations page; `payment_attempts` / notifications / refunds; `forge_outbox` for `payment.settled` and `job.enqueue_requested` (pending rows mean relay has not drained yet); signature/freshness logs; `forge_domain_failures_total{kind="webhook"}` |
| **Remediate** | Fix provider secret; clock skew; wait for outbox relay if enqueue-request is pending; Admin notification redrive (direct enqueue with `payment:redrive:{notification_id}`) only when the outbox row is missing; never bypass verify in prod |
| **Verify** | Replay fixture once → mark_paid; second replay idempotent; Jobs → Runs shows `payment.settled` after relay |

## Stuck payment (pending / unknown)

| | |
|--|--|
| **Diagnose** | `GET /admin/payment-health`; attempt detail; reconcile job runs; provider query |
| **Remediate** | Admin reconcile on the attempt; if past TTL expect close→`expired`; do not manually mark paid |
| **Verify** | Health counters drop; attempt reaches terminal status |

## Refund pending / abnormal

| | |
|--|--|
| **Diagnose** | Refund detail + provider refund query; refund notify route `/webhooks/payment/{provider}/{binding}/refund` |
| **Remediate** | Wait for refund notify or refund reconcile job; ABNORMAL→SUCCESS is recorded as `payment_refund/recovered` |
| **Verify** | Refund `succeeded`/`failed`; attempt derived status updated |

## Late paid after expiry

| | |
|--|--|
| **Diagnose** | Callback returns 409; notification `Rejected`; metric `payment_callback/late_paid` |
| **Remediate** | Manual ops review + operator refund path if money moved; never auto-settle expired attempts from late callbacks |
| **Verify** | No new `payment.settled` outbox row for that attempt |

## Settlement conflict

| | |
|--|--|
| **Diagnose** | `payment_settlement/conflict`; order status after 0-row `mark_paid` |
| **Remediate** | Inspect order lifecycle; fix concurrent cancel/paid race; replay only when order is still payable or already paid |
| **Verify** | Job no longer dead-letters on conflict after order state is consistent |

## Payment rate-limit block

| | |
|--|--|
| **Diagnose** | HTTP 429 / `PAYMENT_RATE_LIMITED`; `payment_rate_limit/blocked` |
| **Remediate** | Back off client/provider retries; confirm limiter store healthy (503 = fail closed); webhook limit is 6000/min per binding |
| **Verify** | Traffic resumes under limit; no open fail-open path |

## Payment migration preflight

| | |
|--|--|
| **Diagnose** | Host migrate applied the payment baseline (`0001_baseline.sql`, includes `payment_rate_limits`) |
| **Remediate** | Run migrations before enabling rate-limited create/refund/webhook paths in a new environment |
| **Verify** | `\d payment_rate_limits` exists; create/refund/webhook succeed under limit |

## Tenant

| | |
|--|--|
| **Symptom** | Boot fail-closed; cross-tenant bleed; module refused |
| **Diagnose** | Boot preflight logs; `docs/ops/MULTI-TENANCY.md`; profile module list |
| **Remediate** | Align tenant mode with Module allowlist; fix scope grants; do not disable fail-closed |
| **Verify** | Login as two tenants; lists scoped; `/ready` 200 |

## Worker profile probe

`--role worker` / `apps/worker` binds **no HTTP**. Liveness is the probe file:

| Env | Default |
|-----|---------|
| `FORGE_WORKER_PROBE_PATH` | `.dev/worker.probe` |

The worker refreshes the file mtime/contents while `run_forever` is alive. Alert if
mtime older than `2 × FORGE_JOB_IDLE_MS` (idle sleep) + 30s slack.
## Platform secrets (AEAD envelope)

Vault secrets (i/credential/<id>, integration keys) are sealed with
AES-256-GCM before they reach the backing store; identity is the
`FORGE_SECRET_ENVELOPE_KEY` (64 hex chars) plus
`FORGE_SECRET_ENVELOPE_VERSION` (default 1). Environment references are never
sealed.

| | |
|--|--|
| **Symptom** | `SECRET_DECRYPT_FAILED` / `secret_previous_key_expired` on resolve, or every AI credential fails after a deploy |
| **Diagnose** | Check `FORGE_SECRET_ENVELOPE_KEY` length/content (64 hex chars) and that the version matches the one used when the row was written (`forge_platform_secrets.version`); `FORGE_SECRET_ENVELOPE_KEY` absent means the store is unwrapped, so previously sealed rows cannot be read |
| **Remediate** | Restore the exact key first. To rotate: deploy the new key as the current version, keep the old key usable by extending its window (`EnvelopeSecretStore::rotate` semantics) until re-writes finish, then re-save credentials through the Admin UI, then drop the old key |
| **Verify** | `resolve` returns the plaintext, no `SECRET_DECRYPT_FAILED` in logs, an AI call succeeds |

Rows live in `forge_platform_secrets` (ciphertext bytes only); a backup without
the key material is unrecoverable, so store the key with the same care as the
database.

## Webhooks

Delivery worker runs only when `FORGE_WEBHOOK_SECRET` is set (loopback hosts
never send by default). Tuning: `FORGE_WEBHOOK_MAX_ATTEMPTS` (5),
`FORGE_WEBHOOK_BATCH` (20), `FORGE_WEBHOOK_INTERVAL_SECS` (15),
`FORGE_WEBHOOK_TIMEOUT_SECS` (10); `0` means "use the default".

| | |
|--|--|
| **Symptom** | Subscriber misses events; deliveries pile up; receiver rejects signatures |
| **Diagnose** | `forge_webhook_deliveries` rows with `state='pending'` and growing `attempts`; `forge_domain_failures_total{kind="webhook"}` for failure counts (there is no per-delivery gauge yet); worker logs `webhook pass` (delivered/retried/dead); receiver must verify `x-forge-signature: sha256=<hmac>` over the raw body with the same secret |
| **Remediate** | Fix the receiver or the URL, then let backoff retry; a delivery that reached `dead` needs an explicit requeue after the cause is fixed; never change `FORGE_WEBHOOK_SECRET` without rotating on the receiver at the same time |
| **Verify** | New event is delivered once, `dead` count stops growing, signature check passes |

## Tenant retention

`system.tenant.purge` runs daily. It is **dry-run** unless
`FORGE_TENANT_PURGE_APPLY=1`; the window is
`FORGE_TENANT_RETENTION_DAYS` (default 30) measured from the tenant's
`updated_at`.

| | |
|--|--|
| **Symptom** | A deleted tenant still lists data, or a tenant vanished too early |
| **Diagnose** | Job run result shows `due` / `purged` / `applied`; check tenant status (`PendingDeletion`) and `updated_at` |
| **Remediate** | Dry-run first, export via `POST /admin/tenants/{id}/export`, then enable `FORGE_TENANT_PURGE_APPLY` for one pass and turn it back off |
| **Verify** | Exported archive exists, run reports `applied: true` with the expected ids, tenant no longer listed |
