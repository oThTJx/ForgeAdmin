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
- Task 14 SMS template selectors remain stubbed until Task 15 wires `sms_mapping` / opt_out.

## Tasks
- Task 1–13: complete (committed)
- Task 14: in progress (templates page + channelOptions + campaigns locale + deliveries uncertain)
- Task 15: next
- Task 16 + final checkpoint: pending
