# Member distribution (3-level tree, 2-tier commission)

`forge.module.distribution` provides a reusable member distribution network.
Business modules call the same contract with a `source_module` + `source_id`;
the mall uses `source_module = "mall"` and the order id.

## Tree and rules

- Every bound member is a distributor row with an invite code, inviter, depth
  (`1..=3`) and status.
- `max_depth` defaults to 3: self, direct, indirect. Binding a 4th layer fails.
- Cycles and self-binding are rejected; a member can bind only once.
- Commission is paid to two tiers: direct inviter (`first_bps`) and the
  inviter's inviter (`second_bps`). The 3rd layer can earn from its own downline
  but does not receive commission from a 4th-level buyer.
- Rules are tenant-scoped with an optional global default. Distribution is
  disabled by default; enable it in the Admin distribution settings.

## Commission lifecycle

1. `on_paid` creates idempotent commission rows per `(source_module, source_id,
   receiver, tier)`.
2. `frozen_days > 0` puts commission in the frozen account; `release_due` moves it
   to available after the window. Account overview and withdrawal requests run
   the due release first, so a matured balance is spendable without a separate job.
3. `on_refund` reverses commission proportionally to the refund amount, handling
   frozen, available, partially and fully reversed records.
4. Withdrawals: member applies from available balance (minimum + fee rules);
   pending reduces available; rejection returns it; approval then `paid` records
   the withdrawal and increments withdrawn totals.
5. Every balance change writes a `distribution_ledger` row.

## API

Admin (`distribution.access` / `distribution.manage`):

- `GET|POST /admin/distribution/rule`
- `GET /admin/distribution/distributors`
- `GET /admin/distribution/commissions`
- `GET /admin/distribution/withdrawals`
- `POST /admin/distribution/withdrawals/{id}/decide`
- `POST /admin/distribution/withdrawals/{id}/pay`

Member (Bearer `MemberPrincipal`):

- `GET /member/distribution`, `POST /member/distribution/join`
- `POST /member/distribution/bind`
- `GET /member/distribution/team`
- `GET /member/distribution/commissions`, `/ledger`
- `GET|POST /member/distribution/withdrawals`

Mall integration (transactional outbox + jobs, no synchronous call):

- paid order → mall stages `commerce.order.settled` v1; host enqueues
  `distribution.accrue_order`; the job calls
  `on_paid(tenant, buyer, "mall", order_id, paid_cents)`.
- approved refund → mall stages `commerce.order.refunded` v1; host enqueues
  `distribution.reverse_order`; the job calls
  `on_refund(tenant, "mall", order_id, refund_amount)`.
- The tenant comes from the job envelope, never from the payload. Mall no longer
  compiles against or calls distribution; settlement succeeds even when the
  accrual job fails.
- The outbox relay only runs in a process with workers; a deployment without a
  worker does not accrue commissions.

## Tables

`distribution_rule`, `distribution_member`, `distribution_account`,
`distribution_commission`, `distribution_ledger`, `distribution_withdrawal`.
The old `distribution_accrual` capability remains for CPS/affiliate plans and is
separate from the member network.

## UI

The Admin distribution page has distributors, commissions, withdrawals and rule
settings. Member routes are API-only because this repository does not ship the
C‑end storefront shell.
