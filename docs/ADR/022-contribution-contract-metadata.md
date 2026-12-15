# ADR-022: Contribution-carried Capability contract metadata

Status: Accepted  
Date: 2026-12-05  
Depends on: [ADR-021](021-module-bundle-profile.md)

## Context

Plan 1 (AI-Native Foundation) needs machine-readable invokable contracts so
HTTP, Admin, CLI, and Agent Tool surfaces can share one business semantics
source. Earlier drafts risked elevating "Capability" into a sixth composition
noun or reviving `crates/capabilities/`.

ADR-021 already fixed the top-level vocabulary: **Module / Bundle / Profile /
Seam / Contribution**. This ADR ratifies how invokable contract metadata fits
**under** that vocabulary without changing it.

## Decision

1. **ADR-021 nouns stay exclusive at the top level.** Capability, Projection,
   Hook, Tool, and Policy are **not** new assembly nouns and must not appear as
   peers of Module / Bundle / Profile / Seam / Contribution in structure docs.
2. **Capability contract metadata is subordinate.** A Capability is a stable
   invokable **Command / Query / Event** contract (id, version, schemas, policy
   demands, effect, idempotency, audit/trace). It is **carried by** a
   Contribution owned by a Module — never a free-floating catalog entry and
   never a Seam.
3. **Contribution owns registration.** Modules write typed Contribution slots
   in `register`. A future `CapabilityContribution` registers descriptor +
   invokable binding **atomically** (`CapabilityBinding`). Existing Menu /
   Permission / Router / AdminResource / ResourceProvider / Migration /
   JobHandler Contributions remain valid without Capability metadata in this
   phase.
4. **Seam ≠ Capability.** Seam is a Module↔Module dependency contract
   (`provides` / `requires`) that drives compose preflight and activation topo.
   Capability is an invokable business contract. A Seam may enable modules that
   contribute capabilities; it does not name or invoke them.
5. **Projection references a Capability.** HTTP, Admin, CLI, and Agent Tool are
   projections over Capability contracts. **Tool is a `ProjectionKind`**, not a
   Capability kind. JSON invocation is a projection boundary; module handlers
   stay typed Rust.
6. **No parallel package world.** Do not create `crates/capabilities/`,
   `FOUNDATION.md`, or `LAYER-CONTRACTS.md`. Dependency-layer authority stays in
   [`PLATFORM-CONTRACTS.md`](../PLATFORM-CONTRACTS.md). Capability DTOs live in
   `forge-contracts`; Kernel stays generic and must not depend on those DTOs.
7. **Catalog is derived.** Compose/Profile catalog is built only from atomic
   Capability Contributions (observations). Host preflight and
   `forge inspect --json` consume that catalog. Hand-written second catalogs
   are forbidden (same rule as Seam `describe` vs `Module::descriptor`).

### Compatibility note (0.2 MCP)

Read-only MCP meta tools that project `AdminResourceSpec` directly remain a
**temporary exception** to “Projection references a Capability”. New business
capabilities must not be added through `AdminResource` as a substitute
Capability. Prefer catalog Capability bindings exposed through Admin / Agent / MCP
Projections for new tools. (Historical program label: Plan 4A.)

## Ontology consistency checklist

Reject any definition, diagram, or PR that fails **any** of the following.
These four terms are **not** aliases of one another:

| Term | Must mean | Must not mean |
|------|-----------|---------------|
| **Contribution** | Typed merge slot a Module writes in `register` (artifacts ± CapabilityBinding) | A Seam edge; an HTTP/MCP tool; a Capability id by itself |
| **Capability** | Invokable Command/Query/Event **contract metadata** carried by a Contribution | A Module dependency (`provides`/`requires`); a ProjectionKind; a Cargo package tree |
| **Seam** | Module dependency contract driving preflight + activation topo | An invokable handler; a tool schema; a Contribution slot |
| **Projection** | Surface (HTTP / Admin / CLI / Agent Tool) that **references** a Capability | Ownership of business semantics; a CapabilityKind; a Seam |

`ShellPack` (ADR-030) is a navigation projection, not a Capability descriptor.

Checklist gates (fail closed):

- [ ] Does the change keep ADR-021's five top-level nouns exclusive?
- [ ] Is Capability described as Contribution-carried metadata, not a sixth noun?
- [ ] Are Seam edges kept separate from Capability ids / invocations?
- [ ] Is Tool classified under ProjectionKind, never CapabilityKind?
- [ ] Is there no new `crates/capabilities/` (or Extension/plugin synonym)?
- [ ] Is catalog/discovery derived from Contributions, not a hand-written map?
- [ ] Do existing non-Capability Contributions remain valid without metadata?

If any box cannot be checked, the change is inconsistent with this ADR.

## Package / relation examples

### Module → Contribution

`forge-module-crm` owns `MenuContribution` and `AdminResourceContribution`
written in `Module::register` (menus + CRM Admin resources). The Module is
the sole owner; the host only consumes merged Contributions.

### Contribution → CapabilityBinding

A Module contributes `CapabilityContribution` with atomic `CapabilityBinding`s
(each pairs one `CapabilityDescriptor` with one invokable handler). Live
examples: `distribution.accrue`, `payment.create`, `analytics.query`.
Descriptor-only or handler-only registration is invalid. Router / Job /
AdminResource Contributions remain valid for CRUD and non-catalog surfaces.

### Capability → Projection

Agent Tool / HTTP surfaces reference a capability id and must not redefine
effect/policy. Example kinds: `Http`, `Admin`, `Cli`, `AgentTool`. Tool ∈
ProjectionKind.

### Module → Seam

`forge-module-crm` declares business Seam edges on `ModuleDescriptor`.
`forge-module-system` provides `admin.system`. Compose preflight and
`ModuleApp` topo use these edges; they are not Capability ids.

## Consequences

- Docs and gates continue to forbid Extension / plugins / `capabilities/` trees.
- STANDARDS §0 vocabulary table stays five rows; Capability stays in the
  subordinate-metadata note + this ADR.
- Plan 1 runtime (typed descriptors, atomic binding, catalog, preflight,
  `forge inspect --json`) is landed; this ADR remains the ontology authority.
- Contract ownership and layer edges: [`PLATFORM-CONTRACTS.md`](../PLATFORM-CONTRACTS.md).

## References

- Spec ontology: [`docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`](../superpowers/specs/2026-12-04-ai-native-foundation-design.md)
- Plan: [`docs/superpowers/plans/2026-12-04-foundation-contracts-plan.md`](../superpowers/plans/2026-12-04-foundation-contracts-plan.md)
- Composition: [ADR-021](021-module-bundle-profile.md)
