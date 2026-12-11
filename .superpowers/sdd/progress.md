# SMS/Email Outbound Pipeline SDD Progress

Branch: feat/sms-email-outbound-pipeline
Workspace: d:\wwwroot\base-admin (in-place; Tasks 1-2 already on master)
Plan: docs/superpowers/plans/2026-12-10-sms-email-outbound-pipeline.md
Spec: docs/superpowers/specs/2026-12-10-sms-email-outbound-design.md

## Resolutions
- Task 14 frontend paths in the plan (`src/admin/modules`, `src/pages`) are stale; implement under `apps/forge-admin/web/src/modules/ops/messaging/` per AGENTS.md / STANDARDS.
- sqlx tuple FromRow max 16 cols → CampRow/DelRow use `#[derive(sqlx::FromRow)]` + sqlx `derive` feature.
- Task 7: no-queue hosts keep sync fan-out; with queue, publish returns `queued` and `messaging.fanout` drains snapshots.

## Tasks
- Task 1–4: complete
- Task 5: complete (commit 53d2bfed)
- Task 6: complete (commit 72dba758)
- Task 7: complete (pending commit)
- Task 8: next
