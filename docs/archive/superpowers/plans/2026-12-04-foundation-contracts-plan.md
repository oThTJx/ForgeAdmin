> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Foundation Contracts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Establish subordinate capability contract metadata, layer boundaries,
atomic descriptor/handler contracts, and a single catalog used by Profile
validation without changing ADR-021's five top-level nouns.

**Architecture:** Detailed contracts live in `forge-contracts`; the Kernel stays
generic; `forge-compose` builds a catalog from Module-contributed capability
observations. Catalog/preflight runs after contribution registration but before
migrations or listener startup.

**Tech Stack:** Rust 1.85+, serde/semver, Forge Kernel/Contracts/Compose,
PowerShell/Bash dependency gates.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

**Depends on:** Plan 0 Final Checkpoint.

## Global Constraints

- Kernel does not depend on contracts, Modules, runtimes, adapters, or apps.
- Capability contract metadata belongs to one Contribution and one Module.
- Descriptor and invokable binding are registered atomically.
- Seam dependencies remain separate from Capability invocations.
- Tool is a Projection, not a capability contract kind.
- ADR-021 remains the top-level vocabulary; capability metadata never becomes a
  new assembly noun or package tree.
- JSON invocation is a Projection boundary; module internals remain typed Rust
  handlers and JSON is schema-validated before invocation.
- Preflight side-effect boundary is before migrations and listener bind.

## Review Focus

- A duplicate capability id must fail even when handler types differ.
- A capability cannot reference an undeclared permission/policy demand.
- A Profile lacking a required capability must fail before DB mutation.
- Module version incompatibility must fail deterministically.
- Existing Seam topology behavior must not regress.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Kernel accidentally grows a `forge-contracts` dependency | High | `check-dep-edges` fixture asserts Kernel→Contracts is rejected |
| Catalog becomes a second source of truth | High | Catalog is built only from atomic contribution observations; no descriptor-only path |
| Semver change ripples through module descriptors | Med | Task 5 enumerates every constructor/test; default stays `0.1.0` |
| Preflight ordering regresses (migrations before validation) | High | Task 7 integration test uses a migration marker and a fake conflict |

## Open Questions

- Should capability ids be globally unique or namespaced per Module? Decided: globally unique; owner conflicts fail.
- Is a schema checksum required for every capability? Decided: required for any non-`None` `SchemaRef`.

---

### Task 1: Ratify Contribution-Carried Capability Metadata

**Files:**
- Create: `docs/ADR/022-contribution-contract-metadata.md`
- Modify: `docs/PLATFORM-CONTRACTS.md`
- Modify: `docs/ARCHITECTURE.md`
- Modify: `docs/STANDARDS.md`
- Modify: `docs/ROADMAP.md`
- Modify: `AGENTS.md`

**Interfaces:**
- Module owns Contributions.
- Contribution registers runtime artifacts and capabilities.
- Capability metadata is an invokable Command/Query/Event contract carried by a
  Contribution.
- Seam is a Module dependency contract.
- Projection references a Capability; Tool is a ProjectionKind.
- ADR-021 remains unchanged at the top level. No `crates/capabilities/` or
  parallel capability package world is introduced.

- [x] **Step 1: Write an ontology consistency checklist**

Add it as a section of `docs/ADR/022-contribution-contract-metadata.md`. The
checklist must reject definitions that make Seam, Capability, Contribution, or
Projection aliases of one another.

- [x] **Step 2: Write ADR-022 and contract ownership**

Use the ontology above and place the dependency-layer authority in
`docs/PLATFORM-CONTRACTS.md`. Do not create parallel `FOUNDATION.md` or
`LAYER-CONTRACTS.md` authorities.

- [x] **Step 3: Review package examples**

Document one valid example for each relation: Module→Contribution,
Contribution→CapabilityBinding, Capability→Projection, Module→Seam.

- [x] **Step 4: Verify**

Run:

```text
powershell -File scripts/check-standards.ps1
git diff --check
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add docs/ADR/022-contribution-contract-metadata.md docs/PLATFORM-CONTRACTS.md docs/ARCHITECTURE.md docs/STANDARDS.md docs/ROADMAP.md AGENTS.md
git commit -m "docs: ratify contribution-carried capability metadata"
```

### Task 2: Enforce Layer Dependency Fixtures

**Files:**
- Create: `scripts/fixtures/architecture-layers/**`
- Modify: `scripts/check-dep-edges.ps1`
- Modify: `scripts/check-canonical-architecture.ps1`
- Test: `scripts/fixtures/architecture-layers/expected.json`

**Interfaces:**
- Produces failing cases for Kernel→Contracts, Contracts→Runtime,
  Runtime→Module, Adapter→App, Module→sample Module, Profile→Kernel internals.

- [x] **Step 1: Add illegal-edge fixtures**

Each fixture contains a minimal Cargo package plus the exact expected violation
code.

- [x] **Step 2: Run the current gate and confirm gaps**

Run the fixture runner.
Expected: at least one illegal edge is accepted before implementation.

- [x] **Step 3: Add exact package-category checks**

Extend gates without relying on package-name substrings for new categories.

- [x] **Step 4: Verify**

Run:

```text
powershell -File scripts/check-dep-edges.ps1
powershell -File scripts/check-canonical-architecture.ps1
```

Expected: repository passes and every illegal fixture is rejected.

- [x] **Step 5: Commit**

```bash
git add scripts
git commit -m "test: enforce architecture layer fixtures"
```

### Task 3: Add Capability Descriptor Contracts

**Files:**
- Create: `crates/contracts/forge-contracts/src/capability/mod.rs`
- Create: `crates/contracts/forge-contracts/src/capability/descriptor.rs`
- Create: `crates/contracts/forge-contracts/src/capability/policy.rs`
- Create: `crates/contracts/forge-contracts/src/capability/error.rs`
- Create: `crates/contracts/forge-contracts/tests/capability_descriptor.rs`
- Modify: `crates/contracts/forge-contracts/src/lib.rs`

**Interfaces:**

```rust
pub struct SchemaRef {
    pub id: String,
    pub version: semver::Version,
    pub checksum: String,
}

pub struct CapabilityDescriptor {
    pub id: String,
    pub version: semver::Version,
    pub kind: CapabilityKind,
    pub input: Option<SchemaRef>,
    pub output: Option<SchemaRef>,
    pub policy: CapabilityPolicy,
    pub effect: EffectClass,
    pub idempotency: IdempotencyClass,
    pub audit: AuditClass,
    pub trace: bool,
}

pub struct CapabilityPolicy {
    /// Named policy requirement resolved by the Profile policy registry.
    pub policy: String,
    pub permissions: Vec<String>,
    pub scopes: Vec<String>,
    pub obligations: Vec<String>,
}

pub enum CapabilityKind { Command, Query, Event }
pub enum EffectClass { ReadOnly, Mutating, Destructive, External }
pub enum IdempotencyClass { NotApplicable, Supported, Required }
pub enum AuditClass { NotApplicable, BestEffort, Required }
```

`CapabilityPolicy` must not contain only a flat permission string.

Freeze shared diagnostic codes before implementation:

```rust
pub enum CapabilityErrorCode {
    Unknown,
    Duplicate,
    OwnerConflict,
    VersionIncompatible,
    BindingMissing,
    PolicyUnknown,
    SchemaInvalid,
    SchemaVersionUnsupported,
    EffectContractInvalid,
}

impl CapabilityErrorCode {
    pub fn as_code(&self) -> &'static str {
        match self {
            Self::Unknown => "CAPABILITY_UNKNOWN",
            Self::Duplicate => "CAPABILITY_DUPLICATE",
            Self::OwnerConflict => "CAPABILITY_OWNER_CONFLICT",
            Self::VersionIncompatible => "CAPABILITY_VERSION_INCOMPATIBLE",
            Self::BindingMissing => "CAPABILITY_BINDING_MISSING",
            Self::PolicyUnknown => "CAPABILITY_POLICY_UNKNOWN",
            Self::SchemaInvalid => "CAPABILITY_SCHEMA_INVALID",
            Self::SchemaVersionUnsupported => "CAPABILITY_SCHEMA_VERSION_UNSUPPORTED",
            Self::EffectContractInvalid => "CAPABILITY_EFFECT_CONTRACT_INVALID",
        }
    }
}

pub struct CapabilityError {
    pub code: CapabilityErrorCode,
    pub message: String,
}
```

- [x] **Step 1: Write failing descriptor tests**

Reject empty ids, invalid versions, duplicate policy demands, schema refs
without checksums, destructive capabilities without required idempotency, and
mutating capabilities without an audit declaration. Assert exact stable error
codes for each failure.

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-contracts --test capability_descriptor`
Expected: FAIL because the contract does not exist.

- [x] **Step 3: Implement typed builders and validation**

Use a builder returning `Result`; do not add a general schema DSL.

- [x] **Step 4: Add format fixtures**

Test current-major JSON round-trip and unknown-major rejection.

- [x] **Step 5: Verify GREEN**

Run:

```text
cargo test -p forge-contracts
cargo clippy -p forge-contracts --all-targets -- -D warnings
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/contracts/forge-contracts
git commit -m "feat: add capability descriptor contracts"
```

### Checkpoint: after Tasks 1–3

- [x] ADR-022 and the layer fixtures pass
- [x] `CapabilityDescriptor` validation rejects every frozen error case
- [x] `cargo test -p forge-contracts` and `check-dep-edges` pass
- [x] Human review of the descriptor ontology before binding work

### Task 4: Bind Descriptor and Invocation Atomically

**Files:**
- Create: `crates/contracts/forge-contracts/src/capability/binding.rs`
- Create: `crates/contracts/forge-contracts/src/capability/contribution.rs`
- Modify: `crates/contracts/forge-contracts/src/capability/mod.rs`
- Test: `crates/contracts/forge-contracts/tests/capability_binding.rs`

**Interfaces:**

```rust
pub struct CapabilityInvokeContext {
    pub identity: forge_kernel::core::Identity,
    pub trace_id: Option<String>,
    pub idempotency_key: Option<String>,
}

pub trait CapabilityInvoker: Send + Sync {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: serde_json::Value,
    ) -> Pin<Box<dyn Future<Output = Result<serde_json::Value, CapabilityError>> + Send + 'a>>;
}

pub struct CapabilityBinding {
    pub descriptor: CapabilityDescriptor,
    pub invoker: Arc<dyn CapabilityInvoker>,
}

pub struct CapabilityContribution {
    pub bindings: Vec<CapabilityBinding>,
}
```

- [x] **Step 1: Write failing atomicity tests**

Reject a public descriptor-only constructor, duplicate capability ids, and a
binding whose invoker is absent.

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-contracts --test capability_binding`
Expected: FAIL.

- [x] **Step 3: Implement atomic contribution**

Only the paired constructor may be public. Keep projection-specific metadata
outside this contribution. Do not introduce runtime reflection or dynamic
handler lookup.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-contracts`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/contracts/forge-contracts
git commit -m "feat: bind descriptors and invokers atomically"
```

### Task 5: Version Module Contracts Without Capability Re-Declaration

**Files:**
- Modify: `crates/kernel/forge-kernel/src/module/descriptor.rs`
- Modify: `crates/kernel/forge-kernel/src/module/registry.rs`
- Modify: `crates/kernel/forge-kernel/src/module/runner.rs`
- Modify: `crates/modules/forge-module-*/src/lib.rs` (7 modules)
- Modify: `crates/testing/forge-conformance/tests/*.rs` (descriptor fixtures)
- Modify: `crates/kernel/forge-kernel/tests/module_module_lifecycle.rs`
- Create: `docs/CONTRACT-EVOLUTION.md`

**Interfaces:**
- `ModuleDescriptor.version` becomes validated `semver::Version`.
- `ModuleDescriptor` does not list capability ids.
- Capability ownership is derived from the ModuleId of the registration that
  produced `CapabilityContribution`.
- Existing Router/Job/Migration/AdminResource/Provider Contributions remain
  valid without capability metadata.
- Duplicate capability ownership is rejected by the compose catalog after
  registration.

- [x] **Step 1: Write failing lifecycle tests**

Reject invalid Module versions and prove existing Router/Job/AdminResource
Contributions continue to register without capability metadata.

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-kernel --test module_module_lifecycle capability_contract`
Expected: FAIL.

- [x] **Step 3: Implement Kernel-generic version validation**

Do not add capability ids to `ModuleDescriptor` and do not link the Kernel to
`forge-contracts`.

- [x] **Step 4: Document evolution**

Add additive/breaking/deprecation rules for Module and Seam contracts.

- [x] **Step 5: Verify**

Run: `cargo test -p forge-kernel`
Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/kernel crates/modules crates/testing docs/CONTRACT-EVOLUTION.md
git commit -m "feat: validate module versions without capability re-declaration"
```

### Task 6: Build the Single Capability Catalog in Composition

**Files:**
- Create: `crates/compose/forge-compose/src/capability_catalog.rs`
- Modify: `crates/compose/forge-compose/src/lib.rs`
- Modify: `crates/compose/forge-compose/src/patch.rs`
- Modify: `crates/compose/forge-compose/Cargo.toml`
- Test: `crates/compose/forge-compose/tests/capability_catalog.rs`

**Interfaces:**

```rust
pub struct CapabilityObservation {
    pub module_id: forge_kernel::core::ModuleId,
    pub binding: CapabilityBinding,
}

pub struct CapabilityCatalog { /* sorted by capability id */ }

pub enum CapabilityCatalogError {
    Code(CapabilityErrorCode, String),
    Invalid(String),
}

pub fn build_capability_catalog(
    module_ids: &[ModuleId],
    observations: impl IntoIterator<Item = CapabilityObservation>,
) -> Result<CapabilityCatalog, CapabilityCatalogError>;
```

- [x] **Step 1: Write failing catalog tests**

Reject unknown owners, duplicate ids, absent required characteristics,
incompatible versions, and nondeterministic ordering. Assert the frozen codes
`CAPABILITY_UNKNOWN`, `CAPABILITY_DUPLICATE`,
`CAPABILITY_OWNER_CONFLICT`, and `CAPABILITY_VERSION_INCOMPATIBLE`.

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-compose --test capability_catalog`
Expected: FAIL.

- [x] **Step 3: Implement catalog in `forge-compose`**

The catalog is built only from atomic capability contributions. No catalog type
or `forge-contracts` dependency is added to `forge-kernel`.

- [x] **Step 4: Add Profile preflight**

Run capability validation after contribution registration and before
migrations/listener startup.

- [x] **Step 5: Verify**

Run:

```text
cargo test -p forge-compose -p forge-kernel
powershell -File scripts/check-dep-edges.ps1
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/compose/forge-compose
git commit -m "feat: build the single capability catalog in composition"
```

### Task 7: Prove Pre-Side-Effect Failure and Removal Safety

**Files:**
- Create: `apps/forge-admin/server/tests/capability_preflight.rs`
- Create: `crates/testing/forge-conformance/tests/removal.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/host.rs`

**Interfaces:**
- Startup order becomes: register Contributions → capability catalog
  preflight → migrations → initialize → listener.
- Removing a non-CRUD Module leaves no host-specific branch.

- [x] **Step 1: Write failing integration tests**

Use a migration marker and a fake capability conflict. Assert no migration
marker or listener is created.

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-admin-server --test capability_preflight`
Expected: FAIL at the required ordering/preflight assertion.

- [x] **Step 3: Implement preflight ordering**

Preserve the single sealed DI graph.

- [x] **Step 4: Verify**

Run:

```text
cargo test -p forge-admin-server --test capability_preflight
cargo test -p forge-conformance --test removal
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server crates/testing/forge-conformance
git commit -m "test: prove preflight ordering and module removal safety"
```

### Final Checkpoint

- [x] `cargo test -p forge-contracts -p forge-kernel -p forge-compose` passes
- [x] `powershell -File scripts/check-dep-edges.ps1` and `check-standards.ps1` pass
- [x] Removing a module leaves no host branch; capability preflight runs before migrations
- [x] `forge inspect --json` can consume the same catalog objects
