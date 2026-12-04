# Production Evidence Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Produce release-grade evidence for observability, compatibility, and
the AI-native foundation without mixing product polish into contract work.

**Architecture:** Reuse the existing tracing, metrics, doctor, and release gates.
Record evidence only after Projections (4A) and Worker (4B) are complete. The
baseline is a scored, reproducible artifact, not a prose claim.

**Tech Stack:** Forge Web/Agent/Jobs, OpenTelemetry-compatible tracing,
PowerShell/Bash gates.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

**Depends on:** Plan 4A (projections) and Plan 4B (worker), both after Plan 0
Final Checkpoint and Plan 1.

## Global Constraints

- No new telemetry stack.
- No second compatibility layer.
- Unsupported contract majors fail closed.
- Foundation acceptance excludes CRUD feature count.
- Evidence is recorded only from a commit that passes `scripts/ci.sh` plus the
  full gate below; no "partially complete" scoring.

## Review Focus

- Trace declarations match actual emitted trace.
- Doctor distinguishes contract, feature, startup, and runtime failures.
- Removed Modules leave no hidden host branch.
- Compatibility policy covers Module, operation, schema, and inspect JSON.
- The baseline names the commit and artifact digests it scored.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Baseline records a different commit than CI passed | High | Baseline step records `git rev-parse HEAD` and the schema checksum |
| Doctor codes drift from the frozen diagnostic set | High | Golden test asserts exact codes |
| Observability adds a second backend | High | Reuse `forge-obs`; no new exporter |
| Network-only advisory data blocks evidence | Med | Baseline notes the limitation; security gate still fails closed |

## Open Questions

- Do we keep the 0.1.x score dimensions for 1.0? Decided: yes, plus ecosystem
  readiness; no feature-count scoring.

---

### Task 1: Harden Observability and Diagnostics

**Files:**
- Modify: `crates/runtime/forge-obs/src/tracing_bridge.rs`
- Modify: `crates/runtime/forge-web/src/metrics.rs`
- Modify: `crates/tools/forge-cli/src/commands/doctor.rs`
- Modify: `docs/security/THREAT-MODEL.md`
- Modify: `docs/STABILITY.md`
- Modify: `docs/UPGRADING.md`
- Test: `crates/runtime/forge-obs/tests/trace_contract.rs`,
  `crates/runtime/forge-web/tests/metrics_contract.rs`,
  `crates/tools/forge-cli/tests/doctor.rs`

**Interfaces:**
- Trace: every capability/HTTP span carries `traceparent`, `capability.id`
  (when present), and a denied-before-execute event; a denied call emits no
  handler span.
- Metrics: `forge_http_requests_total{method,route,status}` and
  `forge_capability_calls_total{capability,decision}` are registered once.
- Doctor: `DoctorReport { code, owner, path, hint }` with stable codes for
  `CONTRACT_VERSION`, `FEATURE_MISSING`, `STARTUP_DI`, `RUNTIME_DOWN`.

- [ ] **Step 1: Write failing tests**

Cover trace propagation, denied-before-execute, unsupported major rejection, and
doctor classification. Assert exact codes, not prose.

- [ ] **Step 2: Verify RED**

Run the three focused suites.
Expected: FAIL.

- [ ] **Step 3: Implement using existing primitives**

Do not add another tracing/metrics backend. Keep human text separate from the
machine code.

- [ ] **Step 4: Verify**

```text
cargo test -p forge-obs -p forge-web -p forge-cli
powershell -File scripts/security-audit.ps1
powershell -File scripts/check-multi-instance.ps1
```

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-obs crates/runtime/forge-web crates/tools/forge-cli docs
git commit -m "feat: contract-level observability and doctor diagnostics"
```

### Task 2: Foundation Acceptance Baseline

**Files:**
- Create: `docs/superpowers/baselines/2026-12-04-ai-native-foundation-acceptance.md`
- Create: `docs/superpowers/baselines/README.md` (index only; ROADMAP/CHANGELOG/README
  are owned by the release-readiness plan Task 7 and the module plan)

- [ ] **Step 1: Record evidence**

Include simple CRUD, no-CRUD command, event consumer, Admin projection, Agent
tool, MCP read tools, Worker role, module stripping, capability catalog,
inspect JSON, and security results. Record `git rev-parse HEAD`, the Admin schema
checksum, and every command's exit status.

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
authoring loop, projection consistency, and ecosystem readiness only. The
baseline file states the commit and the limitations (network-only advisories,
live-model runs).

- [ ] **Step 4: Commit**

```bash
git add docs/superpowers/baselines
git commit -m "docs: record AI-native foundation acceptance baseline"
```
