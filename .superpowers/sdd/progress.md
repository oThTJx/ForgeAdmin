# SMS/Email Outbound Pipeline SDD Progress

Branch: feat/sms-email-outbound-pipeline
Workspace: d:\wwwroot\base-admin (in-place; Tasks 1-2 already on master)
Plan: docs/superpowers/plans/2026-12-10-sms-email-outbound-pipeline.md
Spec: docs/superpowers/specs/2026-12-10-sms-email-outbound-design.md

## Resolutions
- Task 14 frontend paths in the plan (`src/admin/modules`, `src/pages`) are stale; implement under `apps/forge-admin/web/src/modules/ops/messaging/` per AGENTS.md / STANDARDS.
- sqlx tuple FromRow max 16 cols → CampRow/DelRow use `#[derive(sqlx::FromRow)]` + sqlx `derive` feature.
- Task 7: no-queue hosts keep sync fan-out; with queue, publish returns `queued` and `messaging.fanout` drains snapshots.
- Task 8: manual retry resets to pending (attempts=0); queue enqueues deliver; no-queue leaves pending for sweeper/`deliver_once`.
- Task 9: marketing unsubscribe_url is a placeholder until Task 11.
- Task 15: SMS broadcast uses template `sms_mapping` + `SmsOptOut`; integrations fragment 10 drops `forge_sms_templates`; sync path uses `run_fanout_until_idle`; suppressed deliveries record error `suppressed`; Transient defer stays pending.

## Tasks
- Task 1–14: complete (committed)
- Task 15: complete (awaiting commit `feat(messaging): template-driven SMS broadcast`)
- Task 16 + final checkpoint: pending
