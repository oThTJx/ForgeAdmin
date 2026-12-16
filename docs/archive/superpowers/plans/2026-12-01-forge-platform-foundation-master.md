> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Platform Foundation Master Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rebuild Forge as a stable Rust platform foundation while keeping Forge Admin continuously buildable as the reference product.

**Architecture:** Execute six independently reviewable implementation plans in dependency order. Contracts and extension validation stabilize first, then data/auth and Admin semantics, then the shared frontend SDK, asynchronous/Agent runtimes, and finally tooling and release hardening.

**Tech Stack:** Rust 1.85+, Tokio, Axum 0.8, SQLx/PostgreSQL, Redis, Refine, TanStack Query, Vue Query, Rig, OpenTelemetry, optional Temporal and Langfuse adapters.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- Public platform contracts are semver-versioned and classified Stable/Beta/Experimental/Internal.
- Unknown or undeclared authorization actions are denied.
- Missing field/row scope conventions fail closed.
- Extension, route, menu, permission, migration, job, and schema conflicts fail before side effects.
- Every generated frontend artifact carries the Admin schema SHA.
- Business writes requiring mandatory audit and outbox commit atomically.
- Agent run-state formats are versioned and unknown major versions are rejected.
- Temporal and Langfuse remain external systems behind adapters.
- The reference Forge Admin product must build and run after every task.
- Structural changes run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1`; where those scripts encode superseded rules, update the checks and documentation in the same task.

## Review Focus

- A third-party extension declares a valid manifest but supplies a contribution it did not declare; startup must fail before migrations.
- An API-only process unexpectedly starts workers or schedulers; role-specific startup must exclude them.
- An Admin field is hidden for display but remains filterable/sortable/exportable; all paths must apply the same field mask.
- An Agent resumes with pending tool approvals and executes a previously approved tool twice; persisted call IDs and approval records must prevent duplicate execution.
- A refactor leaves two extension/frontend authorities active simultaneously; startup and CI must reject the second authority instead of adapting between them.

---

## Execution Order

```text
P0 Baseline
  └─ Plan 01 Foundation
       ├─ Plan 02 Data and Auth
       │    └─ Plan 03 Admin Backend
       │         └─ Plan 04 Frontend SDK and Shells
       └─ Plan 05 Agent and Background Runtime
            └─ Plan 06 Tooling, Hardening, and Release
```

Plans 02 and 05 may run in parallel after Plan 01 if separate worktrees are used
and Plan 05 does not modify Admin/Data contracts owned by Plan 02.

## Plan Files

1. [Foundation, Core Modules, and Extensions](2026-12-01-forge-platform-01-foundation.md)
2. [Data, Query, and Authorization](2026-12-01-forge-platform-02-data-auth.md)
3. [Admin Specification and Backend](2026-12-01-forge-platform-03-admin-backend.md)
4. [Frontend SDK and Shells](2026-12-01-forge-platform-04-frontend.md)
5. [Agent and Background Runtime](2026-12-01-forge-platform-05-agent-background.md)
6. [Tooling, Hardening, and Release](2026-12-01-forge-platform-06-tooling-release.md)

## Acceptance Traceability

| Spec criterion | Primary evidence owner |
|---|---|
| 1. Minimal app excludes Admin/Agent/Jobs | Plan 06 Task 6 template smoke |
| 2. Worker runs without HTTP | Plan 01 Task 5 |
| 3. API and Worker run separately | Plan 01 Task 5 |
| 4. External extension uses stable API | Plan 06 Tasks 2 and 6 |
| 5. Core and extension conflicts fail before side effects | Plan 01 Tasks 3 and 4 |
| 6. Menu keys exist in every shell | Plan 04 Task 8 |
| 7. One Admin schema drives React/Vue | Plan 04 Tasks 1, 3, 4, and 5 |
| 8. Refine REST conformance | Plan 02 Tasks 2-3 and Plan 04 Task 5 |
| 9. Relations avoid N+1 | Plan 03 Task 4 |
| 10. Custom actions are secured | Plan 03 Task 5 |
| 11. Field/scope rules apply everywhere | Plan 02 Tasks 3 and 6; Plan 03 Tasks 3 and 6 |
| 12. Session invalidation is authoritative | Plan 02 Task 7 |
| 13. Business/audit/idempotency/outbox atomicity | Plan 02 Task 4; Plan 05 Task 2; Plan 06 Task 9 |
| 14. Unique, priority, delayed jobs | Plan 05 Task 1 |
| 15. Temporal conformance | Plan 05 Task 3 |
| 16. Agent resumes across processes | Plan 05 Tasks 6, 8, and 9 |
| 17. Approval and tool claims survive resume | Plan 05 Tasks 6-8 |
| 18. Unified trace context | Plan 05 Tasks 4, 9, and 10; Plan 06 Task 9 |
| 19. Complete generated OpenAPI | Plan 01 Task 6; Plan 03 Tasks 8-9 |
| 20. `forge check` matches startup validation | Plan 06 Task 1 |
| 21. External extension and customer-style app | Plan 06 Tasks 2, 6, and 9 |
| 22. Full CI gate set | Plan 06 Tasks 4, 5, 7, and 9 |
| 23. Capabilities avoid extension infrastructure and extensions use contracts | Plan 01 Tasks 4 and 9; Plan 03 Task 2 |
| 24. One authoritative implementation with no shims, fallbacks, dual writes, or parallel registries | Plan 01 Task 4; Plan 03 Task 2; Plan 04 Tasks 6-8; Plan 06 Task 9 |

## Task 1: Capture The Pre-Refactor Baseline

**Files:**
- Create: `docs/superpowers/baselines/2026-12-01-platform-baseline.md`
- Test: `scripts/check-platform-baseline.sh`
- Modify: `scripts/ci.sh`
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: current workspace commands.
- Produces: baseline commands and known-good outputs consumed by Plans 01-06.

- [x] **Step 1: Write the failing baseline script test**

Create `scripts/check-platform-baseline.sh` so it exits non-zero when
`docs/superpowers/baselines/2026-12-01-platform-baseline.md` is missing or lacks
the headings `Rust`, `Frontend`, and `Security Baseline`.

- [x] **Step 2: Run it and verify failure**

Run: `bash scripts/check-platform-baseline.sh`

Expected: FAIL because the baseline document does not exist.

- [x] **Step 3: Record the baseline**

Run the current CI-equivalent commands and record exact versions, pass/fail
status, ignored integration-test requirements, frontend package names, and
security gate commands under the required headings.

- [x] **Step 4: Wire the script into CI**

Run: `bash scripts/check-platform-baseline.sh`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add docs/superpowers/baselines/2026-12-01-platform-baseline.md scripts/check-platform-baseline.sh scripts/ci.sh .github/workflows/ci.yml
git commit -m "chore: capture platform refactor baseline"
```

## Task 2: Execute Foundation Plan

**Files:**
- Execute: `docs/superpowers/plans/2026-12-01-forge-platform-01-foundation.md`

**Interfaces:**
- Consumes: baseline from Task 1.
- Produces: stable contract crate, extension manifest/preflight API, process-role API, and testkit consumed by Plans 02-06.

- [x] **Step 1: Execute all tasks in Plan 01**

Use the selected execution mode and preserve its task-level commits.

- [x] **Step 2: Run milestone verification**

Run:

```bash
cargo test -p forge-contracts -p forge-extension-api -p forge-kernel
cargo test -p forge-web -p forge-config -p forge-testkit
cargo check -p forge-admin-server
bash scripts/check-platform-baseline.sh
```

Expected: PASS and the existing reference product still starts.

- [x] **Step 3: Review contract stability**

Verify no runtime crate introduces a dependency on an application or adapter.
Record any accepted deviations in the foundation plan.

- [x] **Step 4: Commit milestone marker**

```bash
git commit --allow-empty -m "milestone: foundation contracts and extension preflight"
```

## Task 3: Execute Data And Authorization Plan

**Files:**
- Execute: `docs/superpowers/plans/2026-12-01-forge-platform-02-data-auth.md`

**Interfaces:**
- Consumes: Plan 01.
- Produces: QueryPlan, filter AST, UnitOfWork, and obligation-based authorization consumed by Plans 03-05.

- [x] **Step 1: Execute all tasks in Plan 02**

- [x] **Step 2: Run milestone verification**

Run:

```bash
cargo test -p forge-data -p forge-auth -p forge-admin-runtime
cargo test -p forge-auth-oidc -p forge-auth-saml
cargo test -p forge-admin-runtime --test sql_safety --test p0_security
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 3: Commit milestone marker**

```bash
git commit --allow-empty -m "milestone: typed data and authorization obligations"
```

## Task 4: Execute Admin Backend Plan

**Files:**
- Execute: `docs/superpowers/plans/2026-12-01-forge-platform-03-admin-backend.md`

**Interfaces:**
- Consumes: Plans 01-02.
- Produces: versioned Admin schema, relations, actions, metadata API, and the canonical Refine-compatible CRUD API consumed by Plan 04.

- [x] **Step 1: Execute all tasks in Plan 03**

- [x] **Step 2: Run milestone verification**

Run:

```bash
cargo test -p forge-admin-runtime -p forge-extension-api
cargo test -p forge-admin-server --features orders,crm
pnpm --filter forge-admin-web build
```

Expected: PASS.

- [x] **Step 3: Commit milestone marker**

```bash
git commit --allow-empty -m "milestone: canonical admin backend contract"
```

## Task 5: Execute Frontend Plan

**Files:**
- Execute: `docs/superpowers/plans/2026-12-01-forge-platform-04-frontend.md`

**Interfaces:**
- Consumes: generated Admin schema from Plan 03.
- Produces: shared Admin packages and thin shells consumed by Plan 06 release tests.

- [x] **Step 1: Execute all tasks in Plan 04**

- [x] **Step 2: Run milestone verification**

Run:

```bash
pnpm lint
pnpm typecheck
pnpm build
bash scripts/check-frontend-isolation.sh
```

Expected: PASS across all enabled shells.

- [x] **Step 3: Commit milestone marker**

```bash
git commit --allow-empty -m "milestone: shared admin sdk and thin shells"
```

## Task 6: Execute Agent And Background Plan

**Files:**
- Execute: `docs/superpowers/plans/2026-12-01-forge-platform-05-agent-background.md`

**Interfaces:**
- Consumes: Plans 01-02 and public observability contracts.
- Produces: unique jobs/outbox/workflow adapters, AgentRun state, Rig adapter, approvals, guardrails, and tracing.

- [x] **Step 1: Execute all tasks in Plan 05**

- [x] **Step 2: Run milestone verification**

Run:

```bash
cargo test -p forge-jobs -p forge-workflow -p forge-agent -p forge-obs
cargo test -p forge-agent-rig
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 3: Commit milestone marker**

```bash
git commit --allow-empty -m "milestone: durable background and agent runtime"
```

## Task 7: Execute Tooling And Release Plan

**Files:**
- Execute: `docs/superpowers/plans/2026-12-01-forge-platform-06-tooling-release.md`

**Interfaces:**
- Consumes: Plans 01-05.
- Produces: CLI/doctor/check, conformance, external extension proof, security/release gates, and platform templates.

- [x] **Step 1: Execute all tasks in Plan 06**

- [x] **Step 2: Run full foundation acceptance**

Run:

```bash
bash scripts/ci.sh
bash scripts/e2e-admin.sh
bash scripts/check-platform-baseline.sh
```

Expected: PASS.

- [x] **Step 3: Verify every acceptance criterion**

Walk `## 27. Acceptance Criteria` in the design spec and record evidence for all
23 items in `docs/superpowers/baselines/2026-12-01-platform-acceptance.md`.

- [x] **Step 4: Commit**

```bash
git add docs/superpowers/baselines/2026-12-01-platform-acceptance.md
git commit -m "chore: record forge platform 1.0 acceptance evidence"
```




