# ADR-038: Usage metering is idempotent events plus a daily aggregate

Status: Accepted (2026-12-18)
Date: 2026-12-18

## Context

Metered usage is reported by the process that served the request, and any such
report can be retried — by the caller, by an outbox relay, or by a job retry.
If a retry bills twice, the invoice is wrong; if metering trusts client-supplied
totals, the quota can be evaded. Quota checks also run on the hot path, so they
must be answerable without a full scan.

## Decision

1. **Event store.** `forge_usage_events` is keyed `(tenant_product_id,
   event_id)`; `tenant_id` is not accepted from the caller but selected from
   `forge_tenant_product_instances` for the given instance, so an event cannot be
   attributed to a tenant that does not own the instance.
2. **Idempotent recording.** `record_usage` inserts with
   `ON CONFLICT (tenant_product_id, event_id) DO NOTHING` and returns whether
   the event was new. The daily aggregate is updated only when the insert
   actually happened, so a replayed event neither double-bills nor double-counts
   (`crates/modules/platform/forge-module-system/src/pg_catalog/pg_usage.rs`).
3. **Daily aggregate.** `forge_usage_daily` is keyed
   `(tenant_product_id, metric, day)` and upserted with
   `total = total + EXCLUDED.total`; the day is derived in UTC. Totals for
   quota checks come from the event table (`SUM(amount)`), not from a
   client-provided counter.
4. **Quota and rate, pure and testable.** The runtime
   (`crates/runtime/forge-admin-runtime/src/usage.rs`) keeps the maths pure:
   `check_quota` compares pending usage against a per-metric quota map,
   `check_rate`/`RateLimiter` enforce fixed 60-second windows per
   tenant-product, and `QuotaGuard::admit` runs quota first and rate second,
   returning `quota_exceeded` or `rate_limited`.
5. **One emission path.** Usage is emitted through an installed `UsageSink`
   (`emit`), so a module records a `UsageEvent` and does not write the tables
   itself.

## Consequences

- A retried report is free: the second write is recognised by its event id and
  the aggregate is untouched.
- Quota can be answered from the aggregate/event store, and dry-running a check
  does not mutate anything.
- Event ids are the caller's contract: generating a fresh id per retry would
  silently double-bill, so producers must reuse the id of the unit of work.
- Rate limits are in-memory fixed windows, so they bound one process; a
  deployment-wide cap has to come from the shared quota/usage store, not from
  the limiter.
