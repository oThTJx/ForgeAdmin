# Production Evidence Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Produce release-grade evidence for observability, compatibility, and
the AI-native foundation without mixing product polish into contract work.

**Architecture:** Reuse existing tracing, metrics, doctor, and release gates.
Record evidence from the completed Projects and Worker plans.

**Tech Stack:** Forge Web/Agent/Jobs, OpenTelemetry-compatible tracing,
PowerShell/Bash gates.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

## Global Constraints

- No new telemetry stack.
- No second compatibility layer.
- Unsupported contract majors fail closed.
- Foundation acceptance excludes CRUD feature count.

## Review Focus

- Trace declarations match actual emitted trace.
- Doctor distinguishes contract, feature, startup, and runtime failures.
- Removed Modules leave no hidden host branch.
- Compatibility policy covers Module, operation, schema, and inspect JSON.

---

### Task 1: Harden Observability and Diagnostics

**Files:**
- Modify: `crates/runtime/forge-obs/src/tracing_bridge.rs`
- Modify: `crates/runtime/forge-web/src/metrics.rs`
- Modify: `crates/tools/forge-cli/src/commands/doctor.rs`
- Modify: `docs/security/THREAT-MODEL.md`
- Modify: `docs/STABILITY.md`
- Modify: `docs/UPGRADING.md`

- [ ] **Step 1: Write failing tests**

Cover trace propagation, denied-before-execute, unsupported major rejection, and
doctor diagnostic classification.

- [ ] **Step 2: Verify RED**

Run the focused tests.
Expected: FAIL.

- [ ] **Step 3: Implement using existing primitives**

Do not add another tracing/metrics backend.

- [ ] **Step 4: Verify**

Run:

```text
powershell -File scripts/security-audit.ps1
powershell -File scripts/check-multi-instance.ps1
```

Expected: PASS except documented network-only advisory limitations.

### Task 2: Foundation Acceptance Baseline

**Files:**
- Create: `docs/superpowers/baselines/2026-12-04-ai-native-foundation-acceptance.md`
- Modify: `docs/superpowers/baselines/README.md` (index only; ROADMAP/CHANGELOG/README
  are owned by the release-readiness plan Task 7 and the module plan)

- [ ] **Step 1: Record evidence**

Include simple CRUD, no-CRUD command, event consumer, Admin projection, Agent
tool, MCP read tools, Worker role, module stripping, capability catalog,
inspect JSON, and security results.

- [ ] **Step 2: Run the full gate**

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -j 2 -- -D warnings
cargo test --workspace --all-targets -j 2
pnpm --filter forge-admin-web lint
pnpm --filter forge-admin-web typecheck
pnpm --filter forge-admin-web test
pnpm --filter forge-admin-web build
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
powershell -File scripts/check-canonical-architecture.ps1
node scripts/check-admin-frontends.mjs
powershell -File scripts/security-audit.ps1
```

- [ ] **Step 3: Re-score**

Score composability, contract stability, isolation, security, diagnostics, AI
authoring loop, projection consistency, and ecosystem readiness only.

