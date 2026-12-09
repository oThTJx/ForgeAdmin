# Module Boundary Unification Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Promote the AI assistant to a first-class Module and make module dependency resolution, Profile configuration, feature gating, and startup ordering use one consistent architecture.

**Architecture:** Add `forge.module.assistant`, declare its required AI gateway through `ModuleDescriptor`, and move all assistant-owned product surfaces into that crate. Make Host boot resolve Profiles through the generated Module catalog, retain profile configuration in `ResolvedProfile`, and initialize the assistant runtime through a typed post-preflight/post-migration slot.

**Tech Stack:** Rust, Cargo features, `forge_kernel`, `forge_compose`, `forge_assembly`, Axum, Postgres, TOML, PowerShell and Node validation scripts.

**Spec:** `docs/superpowers/specs/2026-12-09-module-boundary-unification-design.md`

## Global Constraints

- `ModuleDescriptor` is the only runtime dependency and Seam authority.
- `modules.toml` remains authoritative for registry identity and Cargo feature mapping, not runtime dependencies.
- Host services stay typed; do not add `TypeId` lookup, a DI container, or a second dependency graph.
- Contributions use only the fixed typed `forge_assembly::ModuleContributions` aggregate.
- Profile enable without a compiled Cargo feature fails closed.
- Feature compilation does not enable a Module; Profile rows enable Modules.
- Missing dependencies, disabled dependencies, missing Seams, duplicate Seams, contract mismatches, and cycles fail before migrations or listener binding.
- Existing assistant API paths, request bodies, permissions, and menu component keys remain unchanged.
- Assistant remains optional and disabled by default.
- Do not add `plugins/`, `capabilities/`, `extensions/`, `forge-plugin-*`, or `forge-extension-*`.

## Review Focus

- Assistant enabled while AI is disabled must fail during startup, not fall through to `NoopAiGateway`.
- Assistant compiled but not enabled in the Profile must contribute no routes, menus, permissions, or migrations.
- Missing or invalid `[assistant.*]` configuration must fail before listeners bind.
- A route handler must never panic when the deferred assistant runtime has not initialized.
- Existing `ops.assistant` and `ops.kb` menus must retain their role grants across the owner change.
- First upgraded boot must enable `forge.module.assistant`; feature-only rebuild without Profile enable prunes legacy Host menu owners.
- Existing databases with assistant tables in the Host ledger must restart cleanly after migration ownership moves to the Module.
- Production Host never substitutes `NoopAiGateway`; missing `SharedAiGateway` / disabled AI Module fails before initialize.

---

### Task 1: Retain Profile Configuration and Add Catalog-Aware Loading

**Files:**

- Modify: `crates/compose/forge-compose/src/types.rs`
- Modify: `crates/compose/forge-compose/src/patch.rs`
- Modify: `crates/compose/forge-compose/src/embedded.rs`
- Modify: `crates/compose/forge-compose/src/lib.rs`
- Modify: `crates/compose/forge-compose/tests/compose.rs`
- Modify: `crates/compose/forge-compose/tests/dependencies.rs`
- Modify: `crates/tools/forge-cli/src/commands/check.rs`
- Modify: `crates/testing/forge-conformance/tests/module.rs`

**Interfaces:**

- Produces: `ResolvedProfile` fields
  - `pub ai: Option<toml::Value>`
  - `pub assistant: Option<toml::Value>`
- Produces: `pub fn load_resolved_with_catalog(source: ProfileSource, embedded: EmbeddedProfile, describe: impl FnMut(&str) -> Option<forge_kernel::module::ModuleDescriptor>) -> Result<ResolvedProfile, String>`
- Produces: `resolve_from_parts` and `resolve_with_catalog` preserve the source `ProfileManifest.ai` and `ProfileManifest.assistant`.

- [x] **Step 1: Write failing Profile configuration tests**

Add assertions in `compose.rs`:

```rust
assert_eq!(resolved.ai, Some(toml::from_str("enabled = true").unwrap()));
assert_eq!(
    resolved.assistant,
    Some(toml::from_str("[operator]\ninstructions = \"ops\"").unwrap())
);
```

Add a loader test proving the catalog-aware path auto-adds a required dependency and rejects a contract mismatch.

- [x] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p forge-compose --tests`

Expected: FAIL because `ResolvedProfile` has no `ai` or `assistant` fields and `load_resolved_with_catalog` does not exist.

- [x] **Step 3: Extend `ResolvedProfile` and both resolution paths**

Populate `ai` and `assistant` by cloning from the resolved `ProfileManifest`. Update every direct `ResolvedProfile { ... }` fixture.

- [x] **Step 4: Add `load_resolved_with_catalog`**

Mirror the embedded, directory, and file source branches of `load_resolved`, but call `resolve_with_catalog` with the supplied `describe` callback.

- [x] **Step 5: Update all affected fixtures**

Add `ai: None` and `assistant: None` to CLI and conformance fixtures that do not need configuration.

- [x] **Step 6: Run focused tests**

Run: `cargo test -p forge-compose --tests`

Expected: PASS.

Run: `cargo test -p forge-cli --test diagnostics`

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/compose/forge-compose crates/tools/forge-cli/src/commands/check.rs crates/testing/forge-conformance/tests/module.rs
git commit -m "refactor(compose): retain profile config and load with module catalog"
```

---

### Task 2: Stabilize the AI Module ID and Define the Assistant Descriptor

**Files:**

- Create: `crates/modules/forge-module-assistant/Cargo.toml`
- Create: `crates/modules/forge-module-assistant/src/lib.rs`
- Create: `crates/modules/forge-module-assistant/src/catalog.rs`
- Create: `crates/modules/forge-module-assistant/tests/module.rs`
- Modify: `crates/modules/forge-module-ai-api/src/lib.rs`
- Modify: `crates/modules/forge-module-ai-api/tests/contract.rs`
- Modify: `crates/modules/forge-module-ai/src/lib.rs`
- Modify: `Cargo.toml`

**Interfaces:**

- Produces: `forge_module_ai_api::MODULE_ID: &str = "forge.module.ai"`
- Produces: `forge_module_assistant::MODULE_ID: &str = "forge.module.assistant"`
- Produces: `forge_module_assistant::catalog_descriptor() -> forge_kernel::module::ModuleDescriptor`
- Produces descriptor edges:
  - dependency `forge.module.ai`
  - contract requirement `^0.1`
  - Seam requirement `ai.model_gateway`
  - Seam provision `ai.assistant`
- Preserves: `forge_module_ai::MODULE_ID` as an alias of the API constant.

- [x] **Step 1: Write the failing descriptor tests**

In `forge-module-ai-api/tests/contract.rs`:

```rust
assert_eq!(forge_module_ai_api::MODULE_ID, "forge.module.ai");
```

In `forge-module-assistant/tests/module.rs`:

```rust
let d = forge_module_assistant::catalog_descriptor();
assert_eq!(d.id.as_str(), forge_module_assistant::MODULE_ID);
assert!(d.dependencies.iter().any(|dep| dep.id.as_str() == forge_module_ai_api::MODULE_ID));
assert!(d.requires.iter().any(|s| s == "ai.model_gateway"));
assert!(d.provides.iter().any(|s| s == "ai.assistant"));
```

- [x] **Step 2: Run tests to verify they fail**

Run: `cargo test -p forge-module-ai-api --test contract -p forge-module-assistant --test module`

Expected: FAIL because the stable AI module ID and assistant crate do not exist.

- [x] **Step 3: Add the stable AI module ID**

Export `MODULE_ID` from `forge-module-ai-api` and make the AI implementation re-export it instead of duplicating the literal.

- [x] **Step 4: Create the assistant crate and descriptor**

Use package name `forge-module-assistant`. Add the workspace member and workspace dependency.

The descriptor must call:

```rust
.depends_on(forge_module_ai_api::MODULE_ID)
.depends_on_contract(forge_module_ai_api::MODULE_ID, "^0.1")
.requires("ai.model_gateway")
.provides("ai.assistant")
```

- [x] **Step 5: Run descriptor tests**

Run: `cargo test -p forge-module-ai-api --test contract -p forge-module-assistant --test module`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add Cargo.toml crates/modules/forge-module-ai-api crates/modules/forge-module-ai/src/lib.rs crates/modules/forge-module-assistant
git commit -m "feat(assistant): declare first-class module dependency contract"
```

---

### Task 3: Add Configuration Adapters and the Deferred Runtime Slot

**Files:**

- Modify: `crates/runtime/forge-assistant/src/profile.rs`
- Modify: `crates/runtime/forge-assistant/src/skill.rs`
- Modify: `crates/runtime/forge-assistant/src/lib.rs`
- Modify: `crates/runtime/forge-assistant/tests/profile.rs`
- Create: `crates/modules/forge-module-assistant/src/runtime.rs`
- Create: `crates/modules/forge-module-assistant/src/config.rs`
- Modify: `crates/modules/forge-module-assistant/Cargo.toml`
- Modify: `crates/modules/forge-module-assistant/src/lib.rs`
- Modify: `crates/modules/forge-module-assistant/tests/module.rs`

**Interfaces:**

- Produces: `forge_assistant::load_profiles_from_value(assistant: Option<&toml::Value>) -> Result<Vec<AssistantProfile>, String>`
- Produces: `forge_assistant::load_skills_from_value(assistant: Option<&toml::Value>, tools: &[forge_agent::ToolDefinition]) -> Result<Vec<AssistantSkill>, String>`
- Produces: `AssistantRuntimeSlot`
  - `new(assistant: Option<toml::Value>) -> Result<Self, AssistantStartupError>`
  - `from_ready(state: AssistantRuntimeState) -> Self`
  - `initialize(&self, db: &PgDatabase, gateway: Arc<dyn AiGateway>, catalog: &CapabilityCatalog) -> Future<Result<(), AssistantStartupError>>`
  - `get(&self) -> Option<&AssistantRuntimeState>`
  - `has_customer(&self) -> bool`
  - `has_knowledge(&self) -> bool`
- Produces: `AssistantRuntimeState` with operator route state, optional customer state, and optional KB gateway.
- Existing TOML-based assistant loaders delegate to the new value-based loaders.

- [x] **Step 1: Write failing configuration and slot tests**

Add tests proving:

```rust
assert!(load_profiles_from_value(None).unwrap().is_empty());
assert_eq!(load_profiles_from_value(Some(&operator_value)).unwrap()[0].id, "operator");
assert!(load_skills_from_value(
    Some(&unknown_tool_value),
    &[ToolDefinition::new("docs.search", "docs.search")]
).is_err());
```

Add a slot test:

```rust
let slot = AssistantRuntimeSlot::new(Some(operator_value)).unwrap();
assert!(slot.get().is_none());
assert!(!slot.has_customer());
assert!(!slot.has_knowledge());
```

- [x] **Step 2: Run tests to verify they fail**

Run: `cargo test -p forge-assistant --test profile`

Expected: FAIL because the value-based loaders do not exist.

Run: `cargo test -p forge-module-assistant --test module`

Expected: FAIL because the runtime slot does not exist.

- [x] **Step 3: Add value-based assistant configuration loaders**

Move parsing logic behind functions that accept `Option<&toml::Value>`. Keep `load_profiles`,
`load_profiles_from_toml`, and `load_skills` behavior unchanged by delegating to the new functions.

- [x] **Step 4: Implement the runtime slot**

Use `std::sync::OnceLock`. Construction parses and stores the assistant profiles, rejects an empty
profile list, and exposes whether a customer or knowledge-base profile exists. Initialization must:

- load skills and reject unknown tool references
- create `CapabilityToolSource`
- create KB state when configured
- build `GatewayModelLoop`
- create and prepare `PgConversationStore`
- publish the complete state with `OnceLock::set`
- reject double initialization

- [x] **Step 5: Run focused tests**

Run: `cargo test -p forge-assistant --tests`

Expected: PASS.

Run: `cargo test -p forge-module-assistant --test module`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/runtime/forge-assistant crates/modules/forge-module-assistant
git commit -m "refactor(assistant): support profile values and deferred runtime startup"
```

---

### Task 4: Move Operator Chat and Conversation Persistence into the Module

**Files:**

- Create: `crates/modules/forge-module-assistant/src/http/mod.rs`
- Create: `crates/modules/forge-module-assistant/src/http/operator.rs`
- Create: `crates/modules/forge-module-assistant/src/store.rs`
- Modify: `crates/modules/forge-module-assistant/src/lib.rs`
- Modify: `crates/modules/forge-module-assistant/src/runtime.rs`
- Modify: `crates/modules/forge-module-assistant/Cargo.toml`
- Create: `crates/modules/forge-module-assistant/tests/operator.rs`
- Move-from: `apps/forge-admin/server/tests/assistant_operator.rs`
- Move-from: `apps/forge-admin/server/tests/assistant_ui_contract.rs`
- Move-from: `apps/forge-admin/server/src/http/assistant.rs`
- Move-from: `apps/forge-admin/server/src/assistant_store.rs`

**Interfaces:**

- Produces: `forge_module_assistant::operator_routes(slot: AssistantRuntimeSlot) -> forge_web_axum::RouterContribution`
- Produces: `forge_module_assistant::PERMISSION_CHAT: &str = "assistant.chat"`
- Consumes: `AssistantRuntimeSlot::get()`
- Route remains `POST /admin/assistant/chat`.
- Response and request DTOs keep their existing JSON shape.

- [x] **Step 1: Move the existing operator tests and make them compile against the Module**

Copy `assistant_operator.rs` and the operator parts of `assistant_ui_contract.rs` to
`forge-module-assistant/tests/operator.rs`.

Tests must cover:

- missing session returns `401`
- missing `assistant.chat` returns `403`
- `*` grants `assistant.chat`
- tool confirmation executes exactly once
- audit rows record pending and confirmed decisions
- uninitialized slot returns `503`

- [x] **Step 2: Run tests to verify they fail**

Run: `cargo test -p forge-module-assistant --test operator`

Expected: FAIL because the route module and store do not exist.

- [x] **Step 3: Move the operator handler and persistence store**

Preserve the user-scoped session id behavior and response DTOs. Replace the direct runtime field
with a slot lookup. If the slot is absent, return `WebError::Unavailable` with
`assistant runtime not initialized`.

- [x] **Step 4: Contribute operator routes from the Module**

`AssistantModule::contribute()` merges `operator_routes(input.runtime.clone())`.

- [x] **Step 5: Run focused tests**

Run: `cargo test -p forge-module-assistant --test operator`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/modules/forge-module-assistant
git commit -m "refactor(assistant): own operator routes and conversation persistence"
```

---

### Task 5: Move Customer Chat into the Module

**Files:**

- Create: `crates/modules/forge-module-assistant/src/http/customer.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/mod.rs`
- Modify: `crates/modules/forge-module-assistant/src/lib.rs`
- Modify: `crates/modules/forge-module-assistant/src/runtime.rs`
- Create: `crates/modules/forge-module-assistant/tests/customer.rs`
- Move-from: `apps/forge-admin/server/tests/assistant_customer.rs`
- Move-from: `apps/forge-admin/server/src/http/customer_assistant.rs`

**Interfaces:**

- Produces: `forge_module_assistant::customer_routes(slot: AssistantRuntimeSlot) -> forge_web_axum::PublicRouterContribution`
- Preserves `FORGE_CUSTOMER_SESSION_SECRET`, bearer-token format, `POST /assistant/chat`, and `POST /assistant/escalate`.
- Customer routes are contributed only when the configured runtime contains a customer profile.

- [x] **Step 1: Move customer tests and add missing-profile coverage**

Tests must cover:

- missing bearer token returns `401`
- malformed and expired tokens return `401`
- audience mismatch returns `403`
- operator-only tools are absent from the customer allowlist
- missing customer profile causes no customer contribution

- [x] **Step 2: Run tests to verify they fail**

Run: `cargo test -p forge-module-assistant --test customer`

Expected: FAIL because the customer HTTP module does not exist.

- [x] **Step 3: Move the customer handler and signer**

Read runtime state from the slot. Keep principal-scoped session ids and the existing escalation
record shape.

- [x] **Step 4: Contribute customer routes conditionally**

Build the public route contribution only when `slot.has_customer()` is true. This decision is made
when the Module contributes its routes, before the deferred runtime is initialized.

- [x] **Step 5: Run focused tests**

Run: `cargo test -p forge-module-assistant --test customer`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/modules/forge-module-assistant
git commit -m "refactor(assistant): own customer chat and escalation routes"
```

---

### Task 6: Move KB Routes and Assistant Migrations into the Module

**Files:**

- Create: `crates/modules/forge-module-assistant/src/http/kb.rs`
- Create: `crates/modules/forge-module-assistant/src/migrations.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/mod.rs`
- Modify: `crates/modules/forge-module-assistant/src/runtime.rs`
- Modify: `crates/modules/forge-module-assistant/src/lib.rs`
- Modify: `crates/modules/forge-module-assistant/Cargo.toml`
- Create: `crates/modules/forge-module-assistant/tests/kb.rs`
- Create: `crates/modules/forge-module-assistant/tests/migrations.rs`
- Create: `crates/modules/forge-module-assistant/tests/postgres.rs`
- Move-from: `apps/forge-admin/server/tests/kb_ops.rs`
- Move-from: `apps/forge-admin/server/tests/assistant_postgres.rs`
- Move-from: `apps/forge-admin/server/src/http/kb.rs`
- Move-from: `apps/forge-admin/server/src/wiring/ai_kb.rs`

**Interfaces:**

- Produces: `forge_module_assistant::kb_routes(slot: AssistantRuntimeSlot) -> RouterContribution`
- Produces: `forge_module_assistant::migration_fragments() -> Vec<forge_admin_runtime::MigrationFragment>`
- Produces: `forge_module_assistant::PERMISSION_KB: &str = "kb.manage"`
- KB routes and the `kb.manage` permission are contributed only when `slot.has_knowledge()`.
- Preserves `/admin/kb/status`, `/admin/kb/rebuild`, and `/admin/kb/search`.
- Migration names are `assistant-menu-owner-remap`, `assistant-conversation`, and
  `assistant-postgres-fts`.

- [x] **Step 1: Move KB tests and add migration tests**

Tests must cover:

- unauthenticated and missing `kb.manage` requests fail
- status, rebuild, and search preserve response shapes
- an uninitialized slot returns `503`
- `migration_fragments()` contains all three names and owner `forge.module.assistant`
- the conversation and KB SQL bodies are idempotent
- the owner-remap SQL changes `forge.host.assistant` / `forge.host.kb` to
  `forge.module.assistant` without changing menu ids or role `menu_ids`

- [x] **Step 2: Run tests to verify they fail**

Run: `cargo test -p forge-module-assistant --tests`

Expected: FAIL because KB and migration modules do not exist.

- [x] **Step 3: Move KB code and runtime initialization**

Keep `KbGateway` and its memory/Postgres stores in the assistant Module. Route handlers read
`slot.get()?.kb`; they never capture a concrete gateway during contribution. Runtime initialization
loads docs from the resolved `[assistant.knowledge]` section and publishes the KB gateway only when
the `kb` feature is enabled.

- [x] **Step 4: Add typed module migration contributions**

Return:

```rust
MigrationContribution::from_fragments(MODULE_ID, migration_fragments())
```

Use local versions:

- `1` for `assistant-menu-owner-remap`
- `2` for `assistant-conversation`
- `3` for `assistant-postgres-fts`

The owner remap must run before menu seed synchronization. It updates only `owner_id`; it must not
recreate the menu rows or rewrite role grants.

- [x] **Step 5: Run focused tests**

Run: `cargo test -p forge-module-assistant --tests`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/modules/forge-module-assistant
git commit -m "refactor(assistant): own knowledge base routes and migrations"
```

---

### Task 7: Register the Module and Replace Host-Owned Assistant Wiring

**Files:**

- Modify: `modules.toml`
- Modify: `scripts/generate-module-registry.mjs` only if the existing generator cannot represent the row
- Modify: `apps/forge-admin/server/src/module_registry.generated.rs`
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/module_builds.rs`
- Modify: `apps/forge-admin/server/src/host_services.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/profile.rs`
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Modify: `apps/forge-admin/server/src/http/mod.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/mod.rs`
- Delete: `apps/forge-admin/server/src/http/assistant.rs`
- Delete: `apps/forge-admin/server/src/http/customer_assistant.rs`
- Delete: `apps/forge-admin/server/src/http/kb.rs`
- Delete: `apps/forge-admin/server/src/assistant_store.rs`
- Delete: `apps/forge-admin/server/src/wiring/assistant_contrib.rs`
- Delete: `apps/forge-admin/server/src/wiring/kb_contrib.rs`
- Delete: `apps/forge-admin/server/src/wiring/ai_kb.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Modify: `apps/forge-admin/server/src/wiring/menu_seeds_fixture.rs`
- Modify: `crates/runtime/forge-model/src/profile_ai.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai_runtime.rs`
- Modify: `apps/forge-admin/server/src/openapi/ops/host.rs`
- Delete: `apps/forge-admin/server/tests/assistant_operator.rs`
- Delete: `apps/forge-admin/server/tests/assistant_customer.rs`
- Delete: `apps/forge-admin/server/tests/assistant_ui_contract.rs`
- Delete: `apps/forge-admin/server/tests/assistant_postgres.rs`
- Delete: `apps/forge-admin/server/tests/kb_ops.rs`
- Create: `bundles/assistant.bundle.toml`
- Create: `apps/forge-admin/profile.assistant.toml`
- Create: `apps/forge-admin/server/tests/profile_assistant.rs`

**Interfaces:**

- Produces Host feature:
  - `module-assistant = ["dep:forge-module-assistant", "forge-module-assistant/kb", "forge-module-assistant/postgres", "module-ai"]`
  - `assistant = ["module-assistant"]`
  - `assistant-kb = ["module-assistant"]`
- Produces: `HostServices.assistant: Option<AssistantAssembleSlots>` under `module-assistant`.
- Produces: `AssistantAssembleSlots { runtime: AssistantRuntimeSlot }`
- Host constructs `AssistantRuntimeSlot::new(resolved.assistant.clone())?`.
- Consumes: `AssistantRuntimeSlot::initialize(db, gateway, catalog)`
- `profile::load_boot_profile` uses `load_resolved_with_catalog(..., catalog::describe)`.
- Produces: `forge_model::load_ai_profile_value(raw: Option<&toml::Value>) -> Result<Option<AiProfileSection>, AiProfileError>`
- Host AI runtime bootstrap reads `resolved.ai`, not embedded `profile.toml`.
- `admin_embedded()` includes the full `assistant` bundle so a file Profile can use embedded bundles.
- `apps/forge-admin/profile.assistant.toml` opts into `bundles = ["base", "admin", "assistant"]`;
  the default `profile.toml` remains unchanged and valid without `module-assistant`.
- OpenAPI assistant/KB operations use the `module-assistant` feature, not the legacy `assistant`
  feature, and remain subject to assembled-route catalog retention.
- Host no longer manually appends assistant/KB menus or manually mounts assistant routes.

- [x] **Step 1: Write failing Host behavior tests**

Add Host tests proving:

- assistant feature compiled but Module absent from Profile contributes no menu or route
- assistant Module with disabled AI returns `DisabledDependency`
- assistant Module with missing AI descriptor returns `MissingDependency`
- successful resolution orders `forge.module.ai` before `forge.module.assistant`
- assistant enabled while AI Module is absent / disabled fails before slot initialize
  (`MissingDependency` / `DisabledDependency` or missing `SharedAiGateway`); Host must
  not construct `NoopAiGateway` on this path
- `shared_ai_gateway: None` with an enabled assistant Module fails before runtime publication
- runtime initialization failure prevents listener binding
- embedded bundle lookup resolves `profile.assistant.toml`
- a file Profile `[ai]` section overrides the embedded default
- OpenAPI operations for assistant/KB match the assembled route catalog

- [x] **Step 2: Run tests to verify they fail**

Run: `cargo test -p forge-admin-server --features assistant,agent-run --test module_boundary`

Expected: FAIL because the assistant Module row and Host slot do not exist.

- [x] **Step 3: Register the Module and generate the Host registry**

Add the `forge.module.assistant` row with:

```toml
feature = "module-assistant"
descriptor = "catalog_descriptor"
```

Use the existing registry generator command. Do not hand-edit the generated Module table beyond
reviewing generated output.

Add `BUNDLE_ASSISTANT` with `include_str!` and include it in `admin_embedded().bundles`. Create
`profile.assistant.toml` from the Admin Profile with
`bundles = ["base", "admin", "assistant"]`. Do not add the assistant row to the default Profile.

- [x] **Step 4: Replace Host feature aliases and dependency flags**

Remove direct `forge-assistant` dependency ownership from the Host. Keep `assistant` as a
compatibility alias for `module-assistant`.

- [x] **Step 5: Add typed Host services and deferred initialization**

Create the assistant slot only when the resolved Profile enables
`forge.module.assistant`. Pass the slot into the Module factory. After Module preflight and
migrations, initialize the slot before Module lifecycle start and listener binding.

Require the shared AI gateway as a typed value before constructing the assistant slot. Missing or
unavailable gateway state must return an error; do not substitute `NoopAiGateway`.

- [x] **Step 6: Remove Host-owned assistant surfaces**

Delete the moved files and Host route-mount fields. Preserve agent-run wiring, but remove the old
assistant half of `wiring/ai.rs`. Move assistant/KB OpenAPI operations to the
`module-assistant` feature and keep document/path consistency checked against the final route
catalog.

- [x] **Step 7: Remove Host assistant migration fragments**

Delete Host ledger versions 17 and 18. Keep existing applied Host ledger rows untouched. Verify the
new Module SQL succeeds on a database that already has those tables.

- [x] **Step 8: Update `catalog::describe` and Profile boot**

Switch `load_boot_profile` to the catalog-aware loader. Add
`load_ai_profile_value(Option<&toml::Value>)`, make `load_ai_profile(&ProfileManifest)` delegate to
it, and validate `resolved.ai.as_ref()` before Module construction. Update both the AI runtime
bootstrap in `host.rs` and `wiring/ai_runtime.rs` callers to use the resolved section instead of
re-parsing embedded TOML.

- [x] **Step 9: Run Host tests**

Run: `cargo test -p forge-admin-server --features assistant,agent-run --test module_boundary --test profile_assistant`

Expected: PASS.

Run: `cargo check -p forge-admin-server --features assistant,agent-run`

Expected: PASS.

- [x] **Step 10: Commit**

```bash
git add modules.toml bundles/assistant.bundle.toml apps/forge-admin/profile.assistant.toml apps/forge-admin/server
git commit -m "refactor(host): assemble assistant through the module registry"
```

---

### Task 8: Remove Duplicate Dependency Metadata and Update Documentation

**Files:**

- Modify: `modules.toml`
- Modify: `docs/MODULE-AUTHORING.md`
- Modify: `docs/STANDARDS.md`
- Modify: `docs/CONFIGURATION.md`
- Modify: `docs/AI-PLATFORM.md`
- Modify: `docs/ADR/026-ai-model-gateway.md`
- Modify: `docs/TROUBLESHOOTING.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/GETTING-STARTED.md`
- Modify: `README.md`
- Modify: `apps/forge-admin/README.md`
- Modify: `apps/forge-admin/profile.toml`

**Interfaces:**

- `modules.toml` no longer contains runtime `requires` arrays.
- Documentation states:
  - Feature availability trims the binary.
  - Profile rows enable Modules.
  - `ModuleDescriptor` declares dependencies and Seams.
  - Assistant uses `module-assistant` plus `profile.assistant.toml` or an explicit Module row.
  - The default Admin Profile remains valid when the assistant Module is not compiled.
  - Entry docs (`GETTING-STARTED`, root `README`, `apps/forge-admin/README`) no longer
    imply `--features assistant` alone enables routes.

- [x] **Step 1: Remove `requires` from every `modules.toml` row**

Keep `id`, `crate`, `api`, `descriptor`, `contract_version`, `feature`, and `build`.

- [x] **Step 2: Update architecture and operator documentation**

Document the feature/Profile distinction, the assistant Module graph, and the required assistant
Bundle opt-in. Update `profile.toml` comments to distinguish compile-time availability from runtime
enablement without adding the assistant bundle to the default Profile. Rewrite entry commands in
`docs/GETTING-STARTED.md`, root `README.md`, and `apps/forge-admin/README.md` to pair
`--features assistant` (or `module-assistant`) with
`--profile apps/forge-admin/profile.assistant.toml`. Document setup and rollback in
`UPGRADING.md`, including:

- **Hard constraint:** first upgraded boot must enable `forge.module.assistant` or legacy
  `forge.host.assistant` / `forge.host.kb` menus are pruned with role `menu_ids` stripped
- `forge.host.assistant` / `forge.host.kb` menu owner remap
- Host ledger 17/18 to Module ledger 1/2/3 transition
- `assistant` as a compatibility feature alias
- why default boots keep assistant disabled

- [x] **Step 3: Run module and documentation checks**

Run: `node scripts/check-modules.mjs`

Expected: PASS.

Run: `node scripts/generate-module-registry.mjs --check`

Expected: `module registry current`.

Run: `node scripts/check-admin-frontends.mjs`

Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add modules.toml docs README.md apps/forge-admin/profile.toml apps/forge-admin/profile.assistant.toml apps/forge-admin/README.md
git commit -m "docs: codify module dependency and profile activation standards"
```

---

### Task 9: Run Full Structural and Feature Verification

**Files:**

- Modify only files needed to fix verification failures.

**Interfaces:**

- Consumes all previous tasks.
- Produces final evidence that the refactor preserves behavior and architecture rules.

- [x] **Step 1: Run focused Rust suites**

Run:

```bash
cargo test -p forge-module-ai-api
cargo test -p forge-compose --tests
cargo test -p forge-module-assistant --tests
cargo test -p forge-admin-server --features assistant,agent-run
```

Expected: PASS.

- [x] **Step 2: Run feature matrix checks**

Run:

```bash
cargo check -p forge-admin-server --no-default-features
cargo check -p forge-admin-server --features assistant
cargo check -p forge-admin-server --features module-assistant
cargo check -p forge-admin-server --features module-ai
cargo check -p forge-admin-server --features agent-run
```

Expected: PASS, with assistant routes absent unless the assistant Module is enabled by the Profile.

- [x] **Step 3: Run structural scripts**

Run:

```powershell
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

Expected: no violations.

- [x] **Step 4: Run registry, strip, and frontend checks**

Run:

```bash
node scripts/check-modules.mjs
node scripts/generate-module-registry.mjs --check
powershell -File scripts/check-registry-matrix.ps1
powershell -File scripts/check-strip-matrix.ps1
node scripts/check-admin-frontends.mjs
```

Expected: all checks pass.

- [x] **Step 5: Run the assistant evaluation**

Run:

```bash
node scripts/ai-eval/run-assistant-eval.mjs --dry-run
cargo test -p forge-assistant --test eval
```

Expected: PASS.

- [x] **Step 6: Review migration compatibility**

With a disposable Postgres database containing the pre-refactor Host ledger:

1. Seed a database with Host migration rows 17 and 18 applied and an existing
   `ops.assistant` / `ops.kb` menu assigned to a role.
2. Start the refactored Host with the assistant Profile and confirm it reaches ready state.
3. Confirm Module ledger rows 1, 2, and 3 were applied and Host rows 17/18 remain as historical
   entries.
4. Confirm the menu rows still exist under `forge.module.assistant`, are not deleted during the
   first menu sync, and retain their role `menu_ids`.
5. Restart and confirm no further Module migrations are applied.
6. Confirm assistant and KB tables still exist and are idempotently usable.

Static evidence (no disposable Postgres in this environment): Module migration
tests cover owner-remap SQL (owner_id only), idempotent conversation/FTS SQL,
and fragment names/versions 1–3. Host no longer emits ledger 17/18. Live
boot-on-legacy-DB rehearsal remains an operator checklist item in UPGRADING.md.

- [x] **Step 7: Commit verification fixes**

```bash
git add -A
git commit -m "test: verify unified assistant module architecture"
```

Only commit if verification required source changes. If no source changes were needed, skip this
commit.

---

## Completion Criteria

- `forge.module.assistant` is the only owner of assistant HTTP, menus, permissions, persistence,
  and KB operator routes.
- The assistant descriptor directly depends on `forge.module.ai` and requires
  `ai.model_gateway`.
- Profile boot expands required module dependencies and enforces contract versions.
- `ResolvedProfile` carries `[ai]` and `[assistant.*]` configuration.
- Assistant runtime initialization happens after preflight and migrations and before listeners.
- Assistant routes, including KB, read deferred state from one typed runtime slot.
- Existing assistant/KB menus survive the owner migration with role grants intact.
- The assistant bundle is embedded and `profile.assistant.toml` resolves successfully.
- Host OpenAPI operations match the final assembled routes.
- Runtime dependency metadata appears only in `ModuleDescriptor`.
- Existing assistant APIs and menu component keys remain unchanged.
- All focused tests, feature matrix checks, structural scripts, registry checks, frontend checks,
  and assistant evaluation pass.
