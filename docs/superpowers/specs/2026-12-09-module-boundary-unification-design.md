# Module Boundary Unification and AI Assistant Module Design

Status: proposed

## Intent

The platform should have one predictable architecture rule:

> A runtime capability with its own lifecycle, configuration, routes, or
> dependency contract is a Module. The Host composes Modules and supplies
> adapters; it does not own product capability semantics.

The immediate inconsistency is the AI assistant. It has a hard dependency on
the AI model gateway, but it is currently a Host Cargo feature. Its routes,
menus, permissions, persistence, and dependency semantics therefore sit
outside the Module/Seam graph.

This design makes the assistant a first-class Module and closes the related
dependency and Profile-config gaps that would otherwise leave the resulting
architecture only partially unified.

## Current State

- `forge.module.ai` provides `ai.model_gateway` and requires
  `platform.secrets`.
- The Host `assistant` feature includes `module-ai`, but the assistant itself
  has no `ModuleDescriptor` and does not require `ai.model_gateway`.
- Assistant and knowledge-base menus, permissions, routes, and conversation
  persistence are owned by the Host.
- Assistant routes are built after capability preflight because the assistant
  tool source needs the final `CapabilityCatalog`.
- `ResolvedProfile` discards the `[ai]` and `[assistant]` profile sections;
  the Host re-parses the embedded profile TOML in separate wiring paths.
- The production Host resolves Profiles with `resolve_from_parts`, so explicit
  module dependency expansion and `contract_req` checks are not part of the
  normal boot path.
- `modules.toml` contains `requires` arrays that are not consumed by the
  registry generator or runtime. Runtime dependency authority is the
  `ModuleDescriptor`.

## Goals

1. Add `forge.module.assistant` as an optional first-class Module.
2. Declare the assistant dependency explicitly:
   - `depends_on(forge.module.ai)`
   - `depends_on_contract(forge.module.ai, "^0.1")`
   - `requires("ai.model_gateway")`
   - `provides("ai.assistant")`
3. Move assistant-owned Menus, Permissions, Router contributions, migrations,
   HTTP handlers, conversation persistence, and KB operator routes into the
   assistant Module.
4. Make the Host resolve Profiles with the generated Module catalog so required
   dependencies are expanded and contract versions are checked before build.
5. Preserve profile configuration through `ResolvedProfile` and pass it to
   Module factories instead of re-reading an embedded TOML file in Host wiring.
6. Make assistant runtime initialization a typed, explicit post-preflight,
   post-migration startup step that fails closed before listeners start.
7. Remove duplicate runtime dependency metadata from `modules.toml`; the
   `ModuleDescriptor` remains the only runtime dependency source.

## Non-Goals

- Changing assistant chat, confirmation, tool authorization, customer identity,
  or knowledge-base behavior.
- Changing `AiGateway` or provider routing semantics.
- Converting durable agent runs, MCP HTTP, or other Host features in this
  change. They are follow-up candidates against the same rule.
- Adding a generic runtime service locator or a second dependency graph.
- Generating assistant code or reintroducing `forge generate`.

## Anti-Goals

- A Host boot check that only special-cases the assistant while leaving its
  routes and contributions outside the Module system.
- A startup path that silently substitutes `NoopAiGateway` when the enabled
  assistant Module cannot resolve its required AI gateway.
- Runtime dependency declarations duplicated in `modules.toml` and
  `ModuleDescriptor`.
- Initializing assistant state before capability preflight or migrations.
- Leaving a route mounted while its required runtime state is unavailable.

## Constraints

- `ModuleDescriptor` remains the only source used by catalog `describe`,
  Seam preflight, and activation topo.
- Contributions use the fixed typed `ModuleContributions` aggregate.
- Host services remain typed; no `TypeId` lookup or global container.
- Axum continues to own production route matching.
- Missing Seam, missing required dependency, disabled dependency, contract
  mismatch, duplicate provider, and dependency cycles fail closed.
- Profile enable without a compiled Cargo feature fails closed.
- Assistant must remain optional in the binary and disabled by default.

## Considered Approaches

### Approach A: Strict Moduleization

Create `forge.module.assistant`, move its product surfaces and persistence into
the Module, and make the Host resolve and start it through the same machinery
as every other Module.

Trade-off: the largest initial refactor, but it removes the architectural
exception and makes dependency enforcement uniform.

### Approach B: Host Feature with Boot Assertion

Keep the assistant in the Host, but add a startup assertion that the AI Module
is enabled and the gateway is not a no-op.

Trade-off: much smaller, but assistant routes, menus, permissions, and
dependencies remain outside the Module/Seam graph. This preserves the split
that caused the inconsistency.

### Decision

Approach A is selected. Approach B is rejected because the requirement is a
clear, standard, unified architecture, not a local guard around an exception.

## Design

### 1. Dependency authority

Runtime dependencies are declared only in `ModuleDescriptor`.

- Remove `requires` arrays from `modules.toml`.
- Keep `modules.toml` authoritative for registry identity: module id, crate,
  API crate, descriptor function, contract version, Cargo feature, and build
  mode.
- Update module-authoring documentation to state that runtime dependencies and
  Seams belong in the descriptor.
- Add a contract test proving the assistant descriptor and the AI descriptor
  expose the expected graph.

`forge-module-ai-api` exports the stable `MODULE_ID = "forge.module.ai"`
constant. Assistant depends on the API crate, not the AI implementation crate.

### 2. Assistant Module

Create `crates/modules/forge-module-assistant`.

The Module owns:

- descriptor and lifecycle
- assistant profile parsing and validation from the resolved profile section
- operator and customer chat routes
- customer session verification
- assistant conversation persistence and migrations
- KB configuration, operator routes, and FTS migration when `kb` is enabled
- menu seeds owned by `forge.module.assistant`
- `assistant.chat` and `kb.manage` permission contributions

The Module also owns a one-time `assistant-menu-owner-remap` migration. It
updates `ops.assistant` from `forge.host.assistant` and `ops.kb` from
`forge.host.kb` to `forge.module.assistant` before menu seed synchronization.
This migration is required because menu upserts only update a row when its
current owner matches the seeded owner; otherwise the stale-owner cleanup
deletes the row and removes related role grants.

The Host continues to own only:

- selection and resolution of the Profile
- construction of the shared `AiGateway`
- injection of the Postgres database
- mounting contributed Axum routers
- running the Host lifecycle

Assistant and KB menus use `owner_id = forge.module.assistant`. They are no
longer appended by Host-owned contribution helpers.

### 3. Two-phase typed startup

The assistant needs the final capability catalog, but the catalog exists only
after all Module contributions are collected and preflighted.

Use a typed `AssistantRuntimeSlot` shared between the Module and Host:

```text
Host creates AssistantRuntimeSlot
  -> HostServices carries the slot
  -> Assistant Module contributes routers backed by the slot
  -> all Module contributions merge
  -> capability preflight succeeds
  -> Module migrations run
  -> Host initializes the slot with PgDatabase + CapabilityCatalog + config
  -> Module lifecycle starts
  -> listeners bind
```

Initialization returns an error if:

- the assistant profile section is absent or invalid
- the capability catalog cannot build the capability tool source
- the conversation or KB schema cannot be prepared
- the shared AI gateway is unavailable

Route handlers also check that the slot is initialized and return a service
unavailable error if startup ordering is ever violated. This is
defense-in-depth; normal Host startup must initialize the slot before binding.

Operator, customer, and KB routes all receive the same `AssistantRuntimeSlot`.
No route constructor accepts a concrete `KbGateway` or `AssistantRuntime`,
because those values do not exist during Module contribution.

### 4. Profile configuration flow

Extend `ResolvedProfile` to retain:

- `ai: Option<toml::Value>`
- `assistant: Option<toml::Value>`

Both `resolve_from_parts` and `resolve_with_catalog` copy these sections from
the resolved `ProfileManifest`.

The Host validates `[ai]` from the resolved profile and the assistant Module
validates `[assistant.*]` from the same resolved profile. Every consumer,
including AI runtime bootstrap and assistant construction, reads the retained
resolved sections. Host code stops re-parsing the embedded profile TOML for
these sections.

### 5. Host resolution

Add a catalog-aware Profile loading path in `forge-compose`:

```text
load_resolved_with_catalog(source, embedded, describe)
```

`forge-admin` uses it with `catalog::describe`. This makes normal boot use the
same dependency expansion and contract checks as `resolve_with_catalog`.

Required module dependencies are auto-added when the descriptor exists.
Missing, disabled, cyclic, or contract-incompatible dependencies fail before
Module construction, migrations, or listener binding.

### 6. Feature and Profile compatibility

The new Cargo feature is `module-assistant`. The existing `assistant` feature
becomes a compatibility alias:

```toml
module-assistant = [
  "dep:forge-module-assistant",
  "forge-module-assistant/kb",
  "forge-module-assistant/postgres",
  "module-ai",
]
assistant = ["module-assistant"]
```

Feature availability only trims the binary. It does not enable a Module.
Profiles enable `forge.module.assistant`.

Add `bundles/assistant.bundle.toml` and embed it in `admin_embedded()` so the
default binary can resolve an opt-in embedded Profile. A Profile opts in with
`bundles = ["base", "admin", "assistant"]` or an explicit Module row. The AI
Module is auto-added from the assistant descriptor.

Keep the default `apps/forge-admin/profile.toml` free of the assistant Module;
the default feature set does not compile it. Add
`apps/forge-admin/profile.assistant.toml` for assistant builds. This keeps
default boots valid while providing a checked-in profile that pairs the
`module-assistant` feature with runtime enablement.

This is an intentional compatibility change: building with `--features
assistant` without enabling the assistant Module no longer exposes assistant
routes. Documentation and release notes must state this explicitly.

### 7. Error semantics

- Assistant Module compiled but not enabled: no routes, menus, permissions, or
  migrations are contributed.
- Assistant Module enabled but `module-assistant` not compiled: catalog feature
  preflight fails.
- Assistant Module enabled without `forge.module.ai`: catalog-aware resolution
  auto-adds it when compiled; otherwise startup fails.
- Assistant Module enabled with a disabled AI dependency: startup fails with
  `DisabledDependency`.
- Missing `ai.model_gateway`: Seam preflight fails.
- AI contract version outside `^0.1`: startup fails with `ContractMismatch`.
- Assistant runtime initialization failure: startup fails before listener
  binding.
- No usable AI gateway is available: assistant runtime initialization fails
  before listener binding. Concretely, Host must pass a present
  `SharedAiGateway` built for an enabled `forge.module.ai`; a missing
  `Option` / disabled AI Module fails closed. Do not construct or substitute
  `NoopAiGateway` (test-only) on the production path.

## Expected Module Graph

```text
forge.module.integrations
  provides platform.secrets
            |
            v
forge.module.ai
  provides ai.model_gateway
            |
            v
forge.module.assistant
  provides ai.assistant
```

Assistant does not depend on the concrete AI implementation crate. It depends
on `forge-module-ai-api` for the stable gateway contract and declares the
module dependency through the stable module id.

## Impact

### New crate and registry rows

- `crates/modules/forge-module-assistant`
- `modules.toml` entry for `forge.module.assistant`
- generated explicit Host registry entry
- `bundles/assistant.bundle.toml`

### Composition and Host

- `forge-compose`: retained Profile config and catalog-aware loading
- `forge-admin-server`: assistant build slots, deferred runtime initialization,
  and removal of assistant-owned product wiring
- Host HTTP assistant/KB modules removed after their logic moves
- Host OpenAPI operations move behind the assistant Module feature or consume
  Module-provided operation metadata; route documentation must match the
  assembled route catalog

### Documentation

- `docs/MODULE-AUTHORING.md`
- `docs/AI-PLATFORM.md`
- `docs/CONFIGURATION.md`
- `docs/UPGRADING.md`
- `docs/ADR/026-ai-model-gateway.md` if the Module boundary changes its
  operational wording

## Verification

All of the following must pass:

- assistant Module descriptor tests
- assistant contribution ownership tests
- assistant menu owner remap test from both legacy Host owners
- assistant operator, customer, UI, and KB HTTP tests
- Postgres assistant persistence test when a database is available
- compose dependency expansion and contract-mismatch tests
- disabled dependency, missing dependency, missing Seam, and cycle tests
- Host feature/Profile fail-closed tests
- embedded assistant bundle resolution test
- custom file Profile `[ai]` override test
- OpenAPI-to-assembled-route consistency test
- unavailable AI gateway startup test
- generated registry drift check
- module strip-matrix check
- `powershell -File scripts/check-standards.ps1`
- `powershell -File scripts/check-dep-edges.ps1`
- `node scripts/check-admin-frontends.mjs`
- `cargo check -p forge-admin-server --features assistant,agent-run`

## Migration Notes

- Existing API paths, request bodies, permissions, and menu component keys stay
  unchanged.
- A deployment that previously enabled only the `assistant` Cargo feature must
  add the `assistant` bundle or assistant Module row to its Profile. The
  checked-in `profile.assistant.toml` is the supported starting point.
- **Hard upgrade constraint:** the first boot after this change must enable
  `forge.module.assistant`. If the binary is rebuilt without Host assistant
  menu helpers and the Profile still omits the Module, seed sync treats
  `forge.host.assistant` / `forge.host.kb` as inactive owners, deletes those
  menu rows, and strips related role `menu_ids` — before any remap can run.
- Assistant schema SQL moves from Host ledger versions 17/18 to the Assistant
  Module ledger. The old Host rows remain valid and are tolerated as historical
  entries; the new Module-owned versions execute the idempotent SQL again. This
  is a deliberate two-ledger transition, not an in-place owner update of the
  old schema rows.
- Menu ownership moves through the assistant Module's
  `assistant-menu-owner-remap` migration so existing menu rows and role links
  survive the first upgraded boot.
- Existing `[ai]` and `[assistant.*]` sections remain valid.

## Left to the Builders

- Exact file splitting inside `forge-module-assistant`.
- Test helper placement and whether legacy Host tests move wholesale into the
  Module crate or keep thin Host integration wrappers.
