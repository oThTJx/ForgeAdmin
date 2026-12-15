# Module Kind And Preflight (W1a) Implementation Plan

> **Superseded naming:** `Plugin` kind / `PluginHost*` errors are now
> **`Hosted`** / `HostedHostMissing` / `HostedChainBroken`
> ([ADR-030](../../ADR/030-module-kind-and-app-scope.md)). Do not reintroduce
> Plugin as a ModuleKind.

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [x]`) syntax for tracking.

**Goal:** Give every Module an explicit product kind and host declaration, and
make compose reject a Hosted module that has no enabled host. W1a changes metadata and
validation only; it does not delete modules, move menus, or flip the
mall/distribution dependency.

**Architecture:** `ModuleDescriptor` gains `module_kind` and `hosts`
(subordinate metadata, ADR-030). `forge_compose` validates R2/R3 after the
dependency closure. Descriptors are the single authority; a generated
`export-module-catalog` JSON feeds scripts, with no toml mirror and no drift
test. Cargo edge rules that would fail before W2 (mall to distribution-api) are
deferred to W2.

**Tech Stack:** Rust 1.88, `forge-kernel`, `forge-compose`, `forge-admin-server`
wiring, `scripts/check-dep-edges.ps1`, `scripts/check-modules.mjs`.

**Spec:** `docs/superpowers/specs/2026-12-14-module-kind-app-scope-design.md`
**Decision:** `docs/ADR/030-module-kind-and-app-scope.md`

## Global Constraints

- `Module / Bundle / Profile / Seam / Contribution` vocabulary stays unchanged.
  `ModuleKind` is subordinate descriptor metadata, not a new top-level noun.
- The field is `module_kind`, never `role` (`ProcessRole` already exists).
- No compatibility shims: no alias field, no dual read of an old kind.
- Descriptor is the single authority. Scripts consume the generated
  `export-module-catalog` JSON; there is no `kind`/`hosts` mirror in
  `modules.toml`.
- No product behavior change in W1a beyond rejecting an enabled Plugin without
  an enabled host. R7 (Internal not catalogued) is a catalog rule, not a
  compose rejection.
- TDD per task: failing test, implementation, focused test run.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Kernel descriptor

- [x] `crates/kernel/forge-kernel/src/module/descriptor.rs`: add
      `pub enum ModuleKind { Platform, App, Plugin, Internal }`, fields
      `module_kind: ModuleKind` and `hosts: Vec<ModuleId>`, builders
      `module_kind(..)` and `hosted_by(..)`.
- [x] Default `module_kind` to `Internal` in `ModuleDescriptor::new` so an
      unannotated module is never advertised as a product.
- [x] `validate()` enforces R1: Plugin has hosts; non-Plugin has none; no
      self-host.
- [x] Re-export `ModuleKind` from `forge_kernel::module`.
- [x] Tests: valid plugin, plugin without host, non-plugin with host,
      self-host.

### Task 2 — Compose preflight

- [x] `crates/compose/forge-compose/src/error.rs`: add
      `PluginHostDisabled { plugin, hosts }` and
      `PluginHostChainBroken { plugin, chain }`.
- [x] `crates/compose/forge-compose/src/patch.rs`: add
      `preflight_module_kinds(resolved, describe)`.
      - For each enabled Plugin, at least one host must be enabled (R2).
      - Follow plugin hosts transitively; the chain must end at an enabled
        non-Plugin; cycles fail (R3).
      - A host that is not compiled (`describe` returns `None`) fails closed.
- [x] Call it from host wiring immediately after `preflight_seams`
      (`apps/forge-admin/server/src/wiring/modules.rs`) and from any other
      profile preflight call site.
- [x] Tests: plugin alone fails; plugin plus enabled host passes;
      plugin→plugin→App passes; chain ending at a disabled host fails; cycle
      fails.
- [x] R7 is not implemented as a compose rejection here. Internal modules
      (worker, health, the optional case-analysis tracer) are enabled by
      profiles; exclusion from the application catalog lands in W3/W4. Do not
      reject Internal modules in compose.

### Task 3 — Annotate existing modules

- [x] Set `module_kind` and `hosts` in every `catalog_descriptor`:

| Module | module_kind | hosts |
|--------|-------------|-------|
| system, task, storage, messaging, integrations | Platform | — |
| payment, ai, assistant, member | Platform | — |
| mall, cms, crm | App | — |
| distribution | Plugin | `forge.module.mall` |
| affiliate | Plugin | `forge.module.mall` |
| orders, health, worker, case_analysis | Internal | — |

- [x] `crm` stays an App (README "Sample CRM" wording is corrected in W0 docs).
- [x] `orders` and `affiliate` are annotated now and deleted in W1b.

### Task 4 — Generated catalog for tooling

- [x] Add `forge-admin-server --bin export-module-catalog` (or an equivalent
      `forge-cli inspect modules --json`) that reads the generated registry and
      prints `{id, module_kind, hosts}` from `Module::descriptor`.
- [x] Scripts consume that JSON at check time (`cargo run --all-features --bin
      export-module-catalog`); do **not** add `kind`/`hosts` to `modules.toml`
      and do not check in a second catalog.
- [x] `scripts/check-modules.mjs`: validate the generated JSON shape (kind
      values, hosts only for plugins); update the script's inputs.
- [x] No drift test and no toml mirror: descriptors are the only source.

### Task 5 — Static dependency gate (narrow scope)

- [x] `scripts/check-dep-edges.ps1`: read `kind` from the generated catalog
      JSON; reject a Platform crate that depends on an App or Plugin crate in
      any dependency section.
- [x] Descriptor-level checks R4/R6 (App to Plugin optional only; Platform not
      a required dependency target of App/Plugin) live in the drift test.
- [x] Do **not** enable the App-to-Plugin Cargo ban in W1a: `mall` still
      depends on `forge-module-distribution-api` until W2 removes it.
      W2 turns the full R4 edge check on in the same change.

### Task 6 — Documentation (W0 completion)

- [x] `docs/STANDARDS.md` §0: state that `ModuleKind` is subordinate descriptor
      metadata (ADR-022 style); the banned `plugins/` trees and `forge-plugin-*`
      packages remain banned; a `Plugin` kind does not reintroduce them.
- [x] `docs/STANDARDS.md` §1 and `docs/MODULE-AUTHORING.md`: every App isolates
      data at persistence boundaries with `ModuleContext.tenant` /
      `RecordScope`; `single` pins `default` and keeps the same schema/code
      path, and the mode changes resolution, not columns.
- [x] `docs/STANDARDS.md` §1: add the R1-R8 summary and link ADR-030.
- [x] `crates/modules/README.md`: add a kind column; fix "Sample CRM" to App;
      mark orders/health/worker/case_analysis as Internal.
- [x] `docs/ADR/030-module-kind-and-app-scope.md`: flip Status to Accepted
      after review.

### Task 7 — Acceptance

- [x] `cargo test -p forge-kernel -p forge-compose`
- [x] Focused server tests: preflight rejection, generated catalog shape
- [x] Profiles boot: `admin`, `api-minimal`, `worker`
- [x] A profile that enables `distribution` without `mall` fails with
      `PluginHostDisabled`
- [x] `powershell -File scripts/check-standards.ps1`
- [x] `powershell -File scripts/check-dep-edges.ps1`
- [x] `node scripts/check-modules.mjs`
- [x] No other product behavior change; no new module kind aliases.

## Risks

- `Internal` default can hide a forgotten product annotation. The generated
  catalog plus the Task 3 table make annotations reviewable.
- Preflight only sees compiled modules. A host omitted by a Cargo feature must
  surface as "host not compiled" and fail closed, not auto-enable.
- The catalog binary must be built with the module feature set under check; CI
  uses `--all-features` so optional modules are included.

## Appendix — W1b deletion inventory (verified, execute after W1a)

`forge-module-orders` references:
workspace `Cargo.toml`; `modules.toml`; `bundles/admin.bundle.toml`; server
`Cargo.toml` feature/dependency; `module_builds.rs`; generated
`module_registry.generated.rs`; `host.rs` settlement sink; `openapi/mod.rs`;
`openapi/admin_crud.rs`; `database/seeders/samples.rs`; `wiring/menu_seeds_fixture.rs`;
`web/src/spec/admin-schema.json`; server tests (`admin_spec_coverage`,
`capability_preflight`, `host_services_required`, `rbac_menu_coverage`,
`seed_defaults`, `seed_startup`, `transactional_events`); crate tests under
`crates/modules/forge-module-orders/tests`; compose/contract/kernel test
fixtures; `crates/tools/forge-cli` inspect/doctor tests and fixtures;
`crates/modules/README.md`.

`forge-module-affiliate` references:
crate directory; workspace `Cargo.toml`; `modules.toml`;
`bundles/commerce.bundle.toml`; server `Cargo.toml` feature/dependency;
`module_builds.rs`; generated registry; `ModuleContributions.distribution_hooks`
(removed with the slot); `wiring/modules.rs` hook install blocks; affiliate
tests; docs references.

Both removals regenerate the module registry, OpenAPI and admin schema in the
same change and migrate touched tests; no feature flag is left behind.
