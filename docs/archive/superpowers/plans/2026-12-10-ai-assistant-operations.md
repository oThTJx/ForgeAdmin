> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Plan D — AI Assistant Operational Excellence

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (if available) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the assistant operable: every SLO signal is emitted, dashboards
and alerts are documented, load/chaos/recovery drills are repeatable, eval and
conformance gate releases, and upgrade/restore is rehearsed.

**Architecture:** Observation only. Add an `AssistantTelemetry` port to
`forge-assistant`, implement it in the host over the existing global
`forge-web-axum::Metrics`, and keep runbooks/scripts outside the request path.
No new observability service, no second metrics registry.

**Tech Stack:** Rust 2021, Prometheus text exposition, GitHub Actions,
PowerShell/Bash, PostgreSQL.

**Spec:** `docs/superpowers/specs/2026-12-10-ai-assistant-hardening-design.md`
(§7, §8)

## Entry Criteria

Plan A green; Plan B/C either landed or their SLO-relevant signals exist. If the
gateway invocation ledger cannot return cost by invocation id, finish Plan C
Task C6 first.

## Global Constraints

- Bounded metric labels only: outcome, kind, route/operation class, never user,
  tenant, run id, prompt text, or error message.
- Telemetry must be best-effort; a metrics failure never fails a turn.
- Dashboards and alerts live in `docs/ops/DASHBOARDS.md`; runbooks in
  `docs/ops/RUNBOOKS.md`.
- Scripts are dry-run by default and destructive only with an explicit flag.
- No Temporal History embed, no mini Langfuse, no new collector.
- Do not commit unless the user explicitly asks.

## Review Focus

- A 3 s provider delay produces TTFT, not `ModelInterrupted`.
- A run paused for approval records approval wait once, not per poll.
- A restart increments a recovery outcome; a duplicate terminal is counted.
- The dashboard panel uses series that actually exist in `/metrics`.
- The load script's dry-run passes without a database; the full run is opt-in.
- The recovery drill proves a resumed run, not just process restart.

## Risks

| Risk | Mitigation |
|------|------------|
| High-cardinality labels | Fixed enums; tests reject run_id/tenant in labels |
| Metrics lock contention on hot path | Record after the event is persisted; no await under lock |
| SLO targets become release theater | CI reads the same series; a missing series is a failure |
| Chaos script kills a shared dev DB | Refuse unless `FORGE_CHAOS_ALLOW=1`; target a dedicated profile |
| Backup restore replays tombstones | Restore checks tombstones before insert; drill asserts |
| Doc drift | `check-docs-claims.mjs` parses the series names from code |

## File Map

| Area | Files |
|---|---|
| Telemetry port | `forge-assistant/src/{telemetry,lib,turn,events}.rs` |
| Host adapter | `apps/forge-admin/server/src/wiring/{assistant_runtime,assistant_telemetry}.rs` |
| Metrics | `crates/adapters/forge-web-axum/src/metrics.rs` |
| Dashboards | `docs/ops/DASHBOARDS.md`, `docs/ops/AI-MODEL-GATEWAY.md` |
| Load | `scripts/load-assistant.{sh,ps1}`, `crates/testing/forge-bench/benches/assistant_turn.rs` |
| Chaos/recovery | `scripts/assistant-chaos.{sh,ps1}`, `scripts/assistant-recovery-drill.{sh,ps1}`, `docs/ops/RUNBOOKS.md` |
| CI/eval | `.github/workflows/ai-gates.yml`, `scripts/ai-eval/run-assistant-eval.mjs`, `scripts/check-docs-claims.mjs` |
| Upgrade/backup | `docs/UPGRADING.md`, `scripts/backup-restore.{sh,ps1}`, `docs/ops/BACKUP.md` |

---

## Task D1: Assistant telemetry port and SLO series

**Files:** `forge-assistant/src/telemetry.rs` (new), `lib.rs`, `turn.rs`,
`events.rs`; `crates/adapters/forge-web-axum/src/metrics.rs`;
`apps/forge-admin/server/src/wiring/{assistant_runtime,assistant_telemetry}.rs`;
tests `forge-assistant/tests/telemetry.rs`.

**Interfaces:**
- Produces: `pub trait AssistantTelemetry: Send + Sync { fn turn_started(&self,
  outcome: &'static str); fn ttft(&self, seconds: f64); fn event_appended(&self,
  kind: &'static str); fn approval_wait(&self, seconds: f64);
  fn recovery(&self, outcome: &'static str); fn terminal(&self, outcome:
  &'static str); fn duplicate_terminal(&self); fn cost(&self, micros: u64); }`.
- Produces: `NoopTelemetry`; `AssistantTurnService::with_telemetry(Arc<dyn ...>)`.
- Host implements `MetricsTelemetry` over `forge_web_axum::install_metrics`.

- [x] **Step 1: Write failing tests with a recording sink**

1. Accept + first delta records one `turn_started` and one `ttft`.
2. Append of each event kind records `event_appended(kind)`.
3. Approval pending → decided records one `approval_wait`.
4. A duplicate terminal records `duplicate_terminal`; a normal terminal records
   `terminal(done|cancelled|failed)`.
5. A panicking telemetry sink does not fail the turn.

- [x] **Step 2: Run and verify**

`cargo test -p forge-assistant --test telemetry`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add the trait + `NoopTelemetry`; thread an optional `Arc<dyn
  AssistantTelemetry>` through `AssistantTurnService`.
- Start the TTFT clock on `accept_turn`; stop on the first `text_delta` append.
  Approval wait starts on `ApprovalRequired` and stops on `ApprovalDecided`.
- Record event append after the store returns, never before.
- Add `Metrics` methods:
  `assistant_turn_total{outcome}`, `assistant_ttft_seconds`,
  `assistant_event_total{kind}`, `assistant_approval_wait_seconds`,
  `assistant_recovery_total{outcome}`, `assistant_terminal_total{outcome}`,
  `assistant_terminal_duplicate_total`, `assistant_cost_micros_total`.
- Implement `MetricsTelemetry` in the host; install it once at startup.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-assistant --test telemetry`
`cargo test -p forge-web-axum`
Expected: PASS; no labels outside the fixed enums.

- [x] **Step 5: Commit (only if the user asked for commits)**

---

## Task D2: Dashboard panels and alert rules

**Files:** `docs/ops/DASHBOARDS.md`, `docs/ops/AI-MODEL-GATEWAY.md`,
`docs/ops/RUNBOOKS.md`, `scripts/check-docs-claims.mjs`.

**Interfaces:**
- Panels: turn outcomes, TTFT p50/p95, approval wait, recovery outcomes,
  terminal duplicates, cost per turn, provider attempt/denial.
- Alerts: TTFT p95 > 2 s (10 min), duplicate terminal > 0, recovery failure
  rate > 1% (15 min), approval wait p95 > 5 s (15 min), no invocations for a
  route with traffic.

- [x] **Step 1: Write the drift check first**

Extend `check-docs-claims.mjs` to parse metric names from
`forge-web-axum/src/metrics.rs` and reject a dashboard/alert name that is not
declared in code.

- [x] **Step 2: Run and verify**

`node scripts/check-docs-claims.mjs`
Expected: FAIL for the new `forge_assistant_*` names.

- [x] **Step 3: Write the docs and alerts**

- Add an "Assistant" section to `DASHBOARDS.md` with PromQL using only the D1
  series.
- Add alert thresholds and the owning runbook link to `RUNBOOKS.md`.
- Document that cost is per invocation and unknown cost is excluded, not zero.
- Do not invent a tenant label; aggregate by route/outcome only.

- [x] **Step 4: Run focused checks**

`node scripts/check-docs-claims.mjs`
`node scripts/check-docs-links.mjs`
Expected: PASS.

- [x] **Step 5: Commit (only if the user asked for commits)**

---

## Task D3: Assistant load and chaos harness

**Files:** `scripts/load-assistant.sh`, `scripts/load-assistant.ps1`,
`scripts/assistant-chaos.sh`, `scripts/assistant-chaos.ps1`,
`crates/testing/forge-bench/benches/assistant_turn.rs`, `docs/TESTING.md`.

**Interfaces:**
- Load: N concurrent conversations × M turns, with a scripted provider; report
  p50/p95 TTFT, p95 turn latency, error rate, event append rate.
- Chaos: `--kill-worker`, `--provider-500`, `--provider-timeout`,
  `--approval-storm`; each runs for a bounded window and prints recovery counts.

- [x] **Step 1: Write a dry-run test**

`bash scripts/load-assistant.sh --dry-run` compiles the bench and exits 0
without a database. Same for PowerShell.

- [x] **Step 2: Run and verify**

`bash scripts/load-assistant.sh --dry-run`
Expected: FAIL — script missing.

- [x] **Step 3: Implement**

- Bench uses the in-memory assistant store + scripted model. `--pg` / `-Pg`
  is reserved: it requires `FORGE_DATABASE_URL` but does **not** switch the
  bench to Postgres yet (honest refuse / label in the JSON summary).
- Load script requires `FORGE_LOAD_ALLOW=1` for a real run; prints a JSON
  summary after `assistant_turn --quick`.
- Chaos script refuses unless `FORGE_CHAOS_ALLOW=1`; targets `--profile worker`
  or a dedicated DB name; never kills an arbitrary process. Full (non-dry-run)
  mode is a **bounded scaffold**: it validates gates and prints the planned
  fault window, it does **not** inject provider faults or kill workers yet.
- Document commands and expected envelopes in `docs/TESTING.md`.

- [x] **Step 4: Run dry-runs**

`bash scripts/load-assistant.sh --dry-run`
`pwsh -File scripts/load-assistant.ps1 -DryRun`
Expected: PASS.

- [x] **Step 5: Commit (only if the user asked for commits)**

---

## Task D4: Recovery drill and runbook

**Files:** `scripts/assistant-recovery-drill.sh`,
`scripts/assistant-recovery-drill.ps1`, `docs/ops/RUNBOOKS.md`,
`forge-module-assistant/tests/recovery.rs`.

**Interfaces:**
- Drill: create a run, pause at approval, start a new service instance, resume,
  assert one terminal event and no duplicate messages.
- Runbook: symptom → check (query/metric) → action → rollback.

- [x] **Step 1: Write the failing integration test**

`recovery_resumes_after_owner_drop`: with PG, start a run, drop the service,
construct a new service, call the recovery tick, assert `Done` and one terminal
event. This is the executable form of the drill.

- [x] **Step 2: Run and verify**

`cargo test -p forge-module-assistant --test recovery recovery_resumes_after_owner_drop`
Expected: FAIL if recovery is incomplete; skip only when the PG feature is off.

- [x] **Step 3: Implement**

- Add the drill script that wraps the test plus a process-level stop/start on a
  dedicated profile.
- Add runbook sections: "run stuck awaiting_tools", "duplicate terminal",
  "approval wake latency", "provider outage", "recovery loop".
- Each step names a metric/query and a safe action; no "restart everything".

- [x] **Step 4: Run the drill**

`bash scripts/assistant-recovery-drill.sh --dry-run`
`cargo test -p forge-module-assistant --test recovery`
Expected: PASS (or explicit skip without PG).

- [x] **Step 5: Commit (only if the user asked for commits)**

---

## Task D5: Eval, conformance, and doc-claim CI gate

**Files:** `.github/workflows/ai-gates.yml`,
`scripts/ai-eval/run-assistant-eval.mjs` (consumed; owned by Plan B Task B10),
`scripts/agent-eval/run-agent-eval.mjs`,
`scripts/check-docs-claims.mjs`, `docs/TESTING.md`.

**Interfaces:**
- Owns the GitHub Actions workflow that Plan B deliberately left out.
- CI job runs: eval `--fail-on-regression`, agent eval, conformance fixtures,
  `check-docs-claims`, `check-docs-links`.
- A missing metric/series or a critical eval regression fails the job.

- [x] **Step 1: Write a failing CI assertion**

Add a `--require-series` check that fails when `assistant_ttft_seconds` is
absent from the code; run it locally.

- [x] **Step 2: Run and verify**

`node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression`
`node scripts/check-docs-claims.mjs`
Expected: FAIL before D1's series exist.

- [x] **Step 3: Implement**

- Add the workflow with a Postgres service, Rust/Node/pnpm setup, and the same
  support matrix conventions as `ci.yml`.
- Cache cargo/pnpm; timeout 20 min.
- Upload the eval JSON summary as an artifact.
- Document the release gate: red eval or missing series blocks merge.

- [x] **Step 4: Run locally**

`node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression`
`node scripts/check-docs-claims.mjs`
`node scripts/check-docs-links.mjs`
Expected: PASS.

- [x] **Step 5: Commit (only if the user asked for commits)**

---

## Task D6: Upgrade and restore rehearsal

**Files:** `docs/UPGRADING.md`, `docs/ops/BACKUP.md`,
`scripts/backup-restore.sh`, `scripts/backup-restore.ps1`,
`forge-assistant/tests/upgrade_formats.rs` (or existing format test).

**Interfaces:**
- Rehearsal: old `AGENT_RUN_FORMAT` JSON → new fields default → resume → one
  terminal; tombstoned run → restore → still tombstoned.
- Runbook: migration order, rollback, verification queries.

- [x] **Step 1: Write failing format/restore tests**

1. A v2 state JSON without `system/history_len/run_deadline/tool_calls_used`
   loads and resumes.
2. A future format is rejected, not defaulted.
3. Backup/restore skips tombstoned runs and logs the skip.

- [x] **Step 2: Run and verify**

`cargo test -p forge-contracts --test upgrade_formats`
`cargo test -p forge-module-assistant --test agent_store restore`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add the format test fixtures and restore assertions.
- Extend `backup-restore` to include `assistant_*` tables and tombstone checks;
  dry-run by default, `--apply` required.
- Write `UPGRADING.md` steps: backup → migrate → verify counts → resume tick →
  rollback.
- Add the exact verification SQL to `BACKUP.md`.

- [x] **Step 4: Run focused checks**

`cargo test -p forge-contracts --test upgrade_formats`
`cargo test -p forge-module-assistant --test agent_store`
`bash scripts/backup-restore.sh --dry-run`
Expected: PASS.

- [x] **Step 5: Commit (only if the user asked for commits)**

---

## Checkpoints

- [x] **Checkpoint D1 (after D1–D2):**
  `cargo test -p forge-assistant --test telemetry`
  `node scripts/check-docs-claims.mjs`
  Review: series exist, docs match, labels bounded.
- [x] **Checkpoint D2 (after D3–D4):**
  `bash scripts/load-assistant.sh --dry-run`
  `bash scripts/assistant-recovery-drill.sh --dry-run`
  Review: no destructive default, recovery proven.
- [x] **Checkpoint D3 (after D5–D6):**
  `node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression`
  `cargo test -p forge-contracts --test upgrade_formats`
  `powershell -File scripts/check-standards.ps1`
  `powershell -File scripts/check-dep-edges.ps1`
  Review: release gate is evidence-based.

## Self-Review

- **Spec coverage:** §7 SLOs (D1/D2), §8 release gate (D5), recovery/upgrade
  (D4/D6), load/chaos (D3).
- **Placeholder scan:** every task has a command, a failing check, and a
  concrete file.
- **Type consistency:** `AssistantTelemetry`, fixed label enums,
  `assistant_*` metrics, `--dry-run`/`--apply` flags.
- **Scope check:** D3/D4 are operational scripts; if the bench needs a new
  harness crate, split it into a tooling plan rather than expanding this one.