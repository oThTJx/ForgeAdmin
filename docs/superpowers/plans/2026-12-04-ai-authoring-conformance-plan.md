# AI Authoring and Conformance Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give AI and human authors deterministic diagnostics, conformance, and
acceptance scenarios without introducing a business-code generator.

**Architecture:** `forge inspect --json` and the Module conformance kit consume
the exact graph/catalog used by startup. Authoring guidance describes decisions,
not templates. Acceptance runs an AI agent against clean fixtures for CRUD and
non-CRUD scenarios.

**Tech Stack:** Rust 1.85+, forge-cli, forge-conformance, serde_json, Vitest only
where Admin projection is exercised.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

## Global Constraints

- Inspect output is versioned and deterministic.
- Conformance consumes compiled descriptors, not source-text scans.
- No `forge generate <resource>` command.
- CI validates deterministic fixtures; a live AI authoring run is periodic
  evidence, not a flaky required CI job.
- CRUD is one scenario, not the dominant path.

## Review Focus

- Inspect output must match startup validation exactly.
- Sorting must be stable across HashMap iteration order.
- AI-generated source must remain editable after the acceptance run.
- Duplicate descriptors and unknown fields must fail closed.
- Non-CRUD reference must not expose Admin metadata accidentally.

---

### Task 1: Add Module Conformance Kit

**Files:**
- Create: `crates/testing/forge-conformance/src/module.rs`
- Modify: `crates/testing/forge-conformance/src/lib.rs`
- Create: `crates/testing/forge-conformance/tests/module.rs`
- Modify: `docs/STANDARDS.md`

**Interfaces:**

```rust
pub struct ModuleConformanceInput {
    pub modules: Vec<Arc<dyn Module>>,
    pub profiles: Vec<ResolvedProfile>,
    pub expected_capabilities: Vec<String>,
}

pub fn assert_module_conformance(input: ModuleConformanceInput);
```

- [ ] **Step 1: Write failing tests**

Use a valid non-CRUD Module, an undeclared contribution, a Seam cycle, and a
shutdown leak.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-conformance --test module`
Expected: FAIL.

- [ ] **Step 3: Implement conformance**

Reuse Kernel/Compose validation. Do not add an independent descriptor parser.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-conformance`
Expected: PASS.

### Task 2: Add Versioned Inspect JSON

**Files:**
- Create: `crates/tools/forge-cli/src/commands/inspect.rs`
- Modify: `crates/tools/forge-cli/src/commands/mod.rs`
- Modify: `crates/tools/forge-cli/src/main.rs`
- Create: `crates/tools/forge-cli/tests/fixtures/inspect/*.json`
- Modify: `crates/tools/forge-cli/tests/cli.rs`

**Interfaces:**

```json
{
  "inspect_schema_version": 1,
  "profile": {},
  "modules": [],
  "seams": [],
  "capabilities": [],
  "projections": [],
  "diagnostics": []
}
```

- [ ] **Step 1: Write failing golden tests**

Assert exact field names, sorted arrays, stable exit codes, and diagnostics for a
missing capability/Seam. Assert `INSPECT_SCHEMA_VERSION_UNSUPPORTED` for an
unknown inspect major.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-cli --test cli inspect`
Expected: FAIL.

- [ ] **Step 3: Implement inspect from startup graph/catalog**

Do not read hand-written catalog files.

- [ ] **Step 4: Add unknown inspect-major rejection**

Consumers must fail rather than guess when the schema major is unsupported.

- [ ] **Step 5: Verify**

Run:

```text
cargo test -p forge-cli --test cli
cargo run -p forge-cli -- inspect --json
```

Expected: PASS and valid JSON.

### Task 3: Add the AI Authoring Decision Guide

**Files:**
- Create: `docs/AUTHORING.md`
- Modify: `AGENTS.md`
- Modify: `docs/STANDARDS.md`
- Modify: `.cursor/rules/forge-standards.mdc`

**Interfaces:**
- Decision guide covers:
  - simple CRUD;
  - custom command;
  - approval workflow;
  - background job;
  - event consumer;
  - storage/provider adapter;
  - Agent Tool projection.
- It must explicitly reject fixed business templates/code generators.

- [ ] **Step 1: Write authoring scenarios**

For each shape, specify required contracts, tests, migrations, policy, and
projection.

- [ ] **Step 2: Add an anti-goal checklist**

Reject hidden host branches, descriptor-only capabilities, manual catalog maps,
and generated files as the authority.

- [ ] **Step 3: Verify links and examples**

Run the standards gate and check all referenced paths exist.

### Task 4: Create AI Authoring Evidence Harness

**Files:**
- Create: `scripts/ai-authoring/README.md`
- Create: `scripts/ai-authoring/scenarios/*.md`
- Create: `scripts/ai-authoring/check-scenario.ps1`
- Create: `scripts/ai-authoring/fixtures/clean-app/**`

**Interfaces:**
- Four scenarios:
  1. add basic dictionary CRUD;
  2. add no-CRUD refund approval;
  3. add event consumer with idempotency;
  4. remove an optional Module.
- Each scenario declares allowed host edits, required files, rejected patterns,
  and gate commands.
- CI runs structural fixture-negative checks and inspect/conformance only.
- A live AI run is recorded as an optional evidence package with prompt, diff,
  failures, and final gates.

- [ ] **Step 1: Add a negative harness test**

Provide a deliberately incomplete scenario and confirm the checker fails.

- [ ] **Step 2: Verify RED**

Run: `powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario incomplete`
Expected: FAIL.

- [ ] **Step 3: Implement checker**

The checker runs compile/tests/inspect and checks structural outcomes. It must
not grep for a preferred implementation body.

- [ ] **Step 4: Run one scenario manually with an AI agent**

Record the prompt, changed-file list, failed attempts, gate results, and final
review comments. This is periodic evidence and is not connected to required CI.

- [ ] **Step 5: Verify**

Run all fixture-negative tests.
Expected: PASS.

### Task 5: Authoring Feedback Quality Gate

**Files:**
- Modify: `crates/tools/forge-cli/src/commands/check.rs`
- Modify: `crates/tools/forge-cli/src/commands/doctor.rs`
- Create: `crates/tools/forge-cli/tests/diagnostics.rs`

**Interfaces:**
- Diagnostics provide stable codes for missing capability, ownership conflict,
  bad descriptor, missing Seam, feature omission, and projection mismatch.

- [ ] **Step 1: Write failing diagnostic tests**

Assert code, owner, path, and actionable hint for each case.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-cli --test diagnostics`
Expected: FAIL.

- [ ] **Step 3: Implement stable diagnostic envelopes**

Keep human text separate from machine code.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-cli`
Expected: PASS.

