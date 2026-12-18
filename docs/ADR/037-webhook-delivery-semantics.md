# ADR-037: Webhook delivery is a durable queue keyed by event id

Status: Accepted (2026-12-18)
Date: 2026-12-18

## Context

Outbound webhooks leave the process, so neither the producer nor the host can
assume an in-memory callback survives a restart, a deploy or a slow receiver. A
queue that re-enqueues the same event on retry duplicates side effects at the
receiver, and a queue that forgets the attempt count retries forever or gives up
silently. Delivery therefore needs three separate guarantees: durability,
identity, and a bounded retry budget.

## Decision

1. **Queue table.** `forge_webhook_deliveries` holds one row per delivery:
   `id` (primary key), `endpoint`, `payload`, `attempts`,
   `next_attempt_unix`, and `state` (`pending` / `dead`), with a
   `(state, next_attempt_unix)` index for the due scan. Production DDL comes
   from the versioned migration; the queue also carries a bootstrap copy for
   scratch databases, and a schema-parity test keeps the two identical
   (`crates/runtime/forge-events/src/webhook_pg.rs`).
2. **Identity and dedupe.** A delivery is identified by its event id, which is
   the primary key. Enqueue is an insert with `ON CONFLICT (id) DO NOTHING` and
   reports whether a row was inserted, so re-delivering the same event is a
   no-op instead of a second delivery.
3. **Attempts and backoff.** Each failure increments `attempts` and schedules
   `now + 2^attempts` seconds, capped at one hour. Reaching `max_attempts` moves
   the row to the `dead` state with no next attempt, and dead rows are readable
   as the dead-letter list (`crates/runtime/forge-events/src/webhook.rs`).
4. **Signature.** The payload is signed with HMAC-SHA256 over the raw bytes and
   rendered as hex; verification compares the expected hex with the presented
   hex in a constant-time-ish loop.
5. **Worker.** `WebhookWorker` is constructed with the signing secret, the
   attempt budget and a batch size, claims due rows in `next_attempt_unix`
   order, and must finish each row as completed or failed — the store exposes no
   "forget" path.

## Consequences

- Delivery is retried until it succeeds or the attempt budget is spent; it is
  not exactly-once, and the event id is what makes a duplicate detectable at the
  receiver.
- A restart loses nothing that reached the queue table, and a slow receiver
  cannot pin memory.
- Dead rows are evidence, not garbage: they stay queryable for triage instead of
  disappearing.
- Two DDL copies exist (migration + bootstrap constant) by design; the parity
  test is the guard, so changing one without the other fails the build.
