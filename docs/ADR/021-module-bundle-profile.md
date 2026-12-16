# ADR-021: Module / Bundle / Profile (DeepSeek Harness–aligned composition)

Status: Accepted
Amended by [ADR-030](030-module-kind-and-app-scope.md) (2026-12-14): adds
`ModuleKind` product identity and application access scope. The `plugins/`
packaging ban is unchanged.
Date: 2026-12-03

## Context

DeepSeek Harness composes a process from Cordis plugins via Profile → ordered Bundles → patch-by-id, with service-driven activation and no privileged product core. Forge already had `Module` + DI but kept a dual worldview (`capabilities` vs `Extension*`) and a hand-wired `host.rs` that bypassed module contributions.

## Decision

1. **Single vocabulary**: Module, Bundle, Profile, Seam, Contribution.
2. **No Extension worldview**: delete `forge-extension-*`, `Extension` trait, `ExtensionHost`, and `apps/*/extensions`. Business packages are Modules.
3. **Bundle** = TOML data under `bundles/`; **Profile** = thin `apps/*` host + `profile.toml`.
4. **Host assembly** only: resolve profile → instantiate modules → `ModuleApp`. No seed/route/permission free-function bypass for hosts.
5. **Breaking cutover**: no dual-read compatibility layer.
6. **Activation order**: `ModuleApp` topo-sorts by explicit `depends_on` **and** Seam
   `requires` → `provides` edges (not Bundle row order).
7. **Migrations / jobs**: Modules register `MigrationContribution` /
   `JobHandlerContribution` (definition + handler); the Profile host installs into
   `JobRegistry` and owns the linear migration ledger.
8. **Single service registry**: Host seeds foundations into `ModuleAppBuilder` →
   modules `register` / `bind*` → host binds Shared* on `ModuleRegistration` →
   `finish()` seals one immutable singleton registry. ADR-025 supersedes the
   scoped/transient runtime-container interpretation of this item.
9. **CRUD providers**: Modules build providers from injected `Executor` and contribute
   `ResourceProviderContribution` (+ optional `bind_named`); host only pairs them with specs.

## Consequences

- `crates/capabilities/` renames to `crates/modules/`.
- Module Cargo packages are `forge-module-*` under `crates/modules/<kind>/`
  (`<kind>` ∈ platform/app/hosted/internal); module **ids** are `forge.module.*`.
  Product host remains `forge-admin-server` / `apps/forge-admin`.
- Standards/CI forbid Extension symbols, public seed/route assembly bypasses, and `plugins/` paths.
- Additional profiles (`api-minimal`, `worker`) prove the base is not Admin-only.
