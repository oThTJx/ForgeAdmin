> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Platform 01: Foundation, Core Modules, and Extensions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Introduce stable platform contracts, core capability modules, an optional extension system, pre-side-effect validation, process roles, and the first platform testkit.

**Architecture:** Keep Kernel module-only, move built-in capabilities to `crates/capabilities`, add an optional extension host for application business extensions, extend Kernel with process roles, and refactor the Forge Admin host startup into role-aware orchestration.

**Tech Stack:** Rust 1.85+, Tokio, semver, thiserror, serde, existing Forge Kernel and extension crates.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- Public platform contracts are semver-versioned and classified Stable/Beta/Experimental/Internal.
- Unknown or undeclared authorization actions are denied.
- Extension, route, menu, permission, migration, job, and schema conflicts fail before side effects.
- Temporal and Langfuse remain external systems behind adapters.
- Forge Admin must build and run after every task.
- Structural changes run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1`; update those checks when a superseded rule conflicts with this plan.

## Review Focus

- Two route contributions `/users/{id}` and `/users/{uid}` from different extensions must conflict.
- A manifest dependencies cycle must fail before extension initialization.
- An extension that declares only `route` capability cannot register a `resource`.
- API-only mode must not start a worker heartbeat or scheduler loop.
- A failed preflight must not apply an extension migration or write a menu seed.

---

### Task 1: Create The `forge-contracts` Crate

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/contracts/forge-contracts/Cargo.toml`
- Create: `crates/contracts/forge-contracts/src/lib.rs`
- Create: `crates/contracts/forge-contracts/src/version.rs`
- Create: `crates/contracts/forge-contracts/src/admin/mod.rs`
- Create: `crates/contracts/forge-contracts/src/agent/mod.rs`
- Create: `crates/contracts/forge-contracts/src/auth/mod.rs`
- Create: `crates/contracts/forge-contracts/src/data/mod.rs`
- Create: `crates/contracts/forge-contracts/src/events/mod.rs`
- Create: `crates/contracts/forge-contracts/src/jobs/mod.rs`
- Create: `crates/contracts/forge-contracts/src/obs/mod.rs`
- Create: `crates/contracts/forge-contracts/src/storage/mod.rs`
- Create: `crates/contracts/forge-contracts/src/web/mod.rs`
- Create: `crates/contracts/forge-contracts/src/workflow/mod.rs`
- Create: `crates/contracts/forge-contracts/tests/public_api.rs`

**Interfaces:**
- Consumes: no Forge runtime or adapter crate; `forge-kernel` is allowed as a
  dependency for shared identity/decision primitives.
- Produces:
  - `forge_contracts::PLATFORM_API_VERSION: PlatformVersion`
  - `forge_contracts::PlatformVersion { major: u16, minor: u16, patch: u16 }`
  - `forge_contracts::CompatibilityLevel { Stable, Beta, Experimental, Internal }`
  - Stable domain modules `admin`, `agent`, `auth`, `data`, `events`, `jobs`,
    `obs`, `storage`, `web`, `workflow`.

- [x] **Step 1: Write the failing public API test**

```rust
use forge_contracts::{CompatibilityLevel, PlatformVersion, PLATFORM_API_VERSION};

#[test]
fn contract_crate_exposes_platform_version_and_compatibility_levels() {
    assert_eq!(PLATFORM_API_VERSION.major, 1);
    assert_eq!(CompatibilityLevel::Stable, CompatibilityLevel::Stable);
}
```

- [x] **Step 2: Run the test and verify it fails**

Run: `cargo test -p forge-contracts --test public_api`

Expected: FAIL because package `forge-contracts` does not exist.

- [x] **Step 3: Add the crate and minimal implementation**

Add workspace member and workspace dependency. Implement `PlatformVersion` with
`Display`, `Ord`, and `is_compatible_with(&self, required: &Self) -> bool`.
Implement `CompatibilityLevel` with serde support. Create the domain modules as
the canonical location for public DTOs and traits added by Plans 02, 03, and 05.
Runtime crates re-export those types but do not redefine them.
`forge-contracts` may depend on `forge-kernel`; it must not depend on Web, Data,
Auth, Admin, Jobs, Agent, Storage, or application runtimes.

- [x] **Step 4: Run the test and verify it passes**

Run: `cargo test -p forge-contracts --test public_api`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/contracts/forge-contracts
git commit -m "feat: add stable platform contracts crate"
```

### Task 2: Add Extension Manifest Types And Validation

**Files:**
- Modify: `crates/extensions/forge-extension-api/Cargo.toml`
- Modify: `crates/extensions/forge-extension-api/src/lib.rs`
- Create: `crates/extensions/forge-extension-api/src/manifest.rs`
- Create: `crates/extensions/forge-extension-api/tests/manifest.rs`

**Interfaces:**
- Consumes: `PlatformVersion`.
- Produces:
  - `ExtensionId::new(&str) -> Result<ExtensionId, ManifestError>`
  - `ExtensionManifest { schema_version, id, version, api_version, display_name_i18n, description_i18n, license, kind, dependencies, optional_dependencies, capabilities, config_schema, health_checks }`
  - `ExtensionDependency { id: ExtensionId, requirement: semver::VersionReq }`
  - `HealthCheckDefinition { id: String, timeout: std::time::Duration }`
  - `ExtensionKind { Compiled, Remote }`
  - `ApiVersionRange { minimum: PlatformVersion, maximum_exclusive: Option<PlatformVersion> }`
  - `ApiVersionRange::accepts(&PlatformVersion) -> bool`

- [x] **Step 1: Write manifest validation tests**

```rust
use forge_extension_api::manifest::{
    ApiVersionRange, ManifestError, ExtensionId, ExtensionManifest,
};
use forge_contracts::PlatformVersion;

#[test]
fn extension_ids_are_reverse_dns_and_stable() {
    assert!(ExtensionId::new("forge.extension.orders").is_ok());
    assert!(matches!(
        ExtensionId::new("Orders"),
        Err(ManifestError::InvalidExtensionId(_))
    ));
}

#[test]
fn api_range_rejects_incompatible_major_version() {
    let range = ApiVersionRange::major_1();
    assert!(range.accepts(&PlatformVersion::new(1, 9, 0)));
    assert!(!range.accepts(&PlatformVersion::new(2, 0, 0)));
}

#[test]
fn manifest_json_round_trips_with_explicit_schema_version() {
    let manifest = ExtensionManifest::compiled("forge.extension.orders", "0.1.0");
    let json = serde_json::to_value(&manifest).expect("serialize");
    assert_eq!(json["schema_version"], "forge.extension/v1");
    let decoded: ExtensionManifest = serde_json::from_value(json).expect("deserialize");
    assert_eq!(decoded.id.as_str(), "forge.extension.orders");
}

#[test]
fn manifest_deserialization_rejects_invalid_extension_id() {
    let mut json = serde_json::to_value(ExtensionManifest::compiled(
        "forge.extension.orders",
        "0.1.0",
    ))
    .unwrap();
    json["id"] = serde_json::json!("Orders");
    assert!(serde_json::from_value::<ExtensionManifest>(json).is_err());
}
```

- [x] **Step 2: Run the tests and verify they fail**

Run: `cargo test -p forge-extension-api --test manifest`

Expected: FAIL because the manifest module and types do not exist.

- [x] **Step 3: Implement manifest types**

Use the `semver` crate for extension version and dependency constraints. Use
`#[serde(deny_unknown_fields)]` for the manifest envelope. Validate:

- Schema version is exactly `forge.extension/v1`.
- Extension ID has at least three dot-separated components.
- Extension ID components contain only lowercase ASCII letters, digits, and `-`.
- Extension version is valid semver.
- Display and description maps contain non-empty locale keys and values.
- License is a valid SPDX expression.
- Dependencies contain stable extension IDs, semver requirements, and declared
  optionality.
- Capability names are unique and non-empty.
- Configuration defaults are represented by a JSON Schema, not ambient values.
- Health checks have stable IDs and bounded timeouts.
- Deserialization revalidates extension IDs and versions rather than trusting JSON.
- API range is non-empty.
- Compiled manifests have no endpoint.
- Remote manifests require an endpoint.

- [x] **Step 4: Run the tests and verify they pass**

Run: `cargo test -p forge-extension-api --test manifest`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/extensions/forge-extension-api/Cargo.toml crates/extensions/forge-extension-api/src crates/extensions/forge-extension-api/tests/manifest.rs
git commit -m "feat: add versioned extension manifest"
```

### Task 3: Add Contribution Descriptors And Preflight Validation

**Files:**
- Create: `crates/extensions/forge-extension-api/src/contribution.rs`
- Create: `crates/extensions/forge-extension-api/src/preflight.rs`
- Modify: `crates/extensions/forge-extension-api/src/lib.rs`
- Create: `crates/extensions/forge-extension-api/tests/preflight.rs`

**Interfaces:**
- Consumes: `ExtensionManifest`, `ExtensionId`.
- Produces:
  - `ContributionKind { Route, OpenApi, Resource, AdminPage, Permission, Menu, RecordAction, BulkAction, PageAction, Migration, Job, Schedule, EventDeclaration, EventSubscription, HealthCheck, Cli, ConfigurationDefault }`
  - `ContributionKind::required_capability(&self) -> &'static str`
  - `ContributionDescriptor { owner: ExtensionId, kind: ContributionKind, key: String, schema_version: u32 }`
  - `ExtensionManifest { ..., contributions: Vec<ContributionDescriptor> }`
  - `ExtensionPreflight::new(platform_version: PlatformVersion)`
  - `ExtensionPreflight::register(&mut self, manifest: ExtensionManifest) -> Result<(), PreflightError>`
  - `ExtensionPreflight::validate(&self) -> Result<PreflightReport, PreflightError>`

- [x] **Step 1: Write conflict tests**

```rust
#[test]
fn normalized_route_params_conflict() {
    let mut check = ExtensionPreflight::new(PlatformVersion::new(1, 0, 0));
    let mut first = ExtensionManifest::compiled("forge.extension.a", "0.1.0");
    first.contributions = vec![ContributionDescriptor::route("GET", "/users/{id}")];
    check.register(first).unwrap();
    let mut second = ExtensionManifest::compiled("forge.extension.b", "0.1.0");
    second.contributions = vec![ContributionDescriptor::route("GET", "/users/{uid}")];
    check.register(second).unwrap();
    assert!(matches!(
        check.validate(),
        Err(PreflightError::DuplicateContribution { .. })
    ));
}

#[test]
fn undeclared_capability_is_rejected() {
    let mut manifest = ExtensionManifest::compiled("forge.extension.a", "0.1.0");
    manifest.capabilities = vec!["health".into()];
    manifest.contributions = vec![ContributionDescriptor::resource("orders")];
    let mut check = ExtensionPreflight::new(PlatformVersion::new(1, 0, 0));
    assert!(matches!(
        check.register(manifest),
        Err(PreflightError::UndeclaredCapability { .. })
    ));
}
```

- [x] **Step 2: Run tests and verify failure**

Run: `cargo test -p forge-extension-api --test preflight`

Expected: FAIL because preflight types do not exist.

- [x] **Step 3: Implement deterministic validation**

Use `BTreeMap`/`BTreeSet` for stable diagnostics. Normalize route parameters to
`{}`. Validate duplicate extension IDs, dependency cycles, missing required
dependencies, incompatible API versions, duplicate contribution kind/key,
duplicate permission/menu/migration/job/schedule/action keys, event references,
and undeclared capabilities. Add typed manifest contribution declarations and
require every descriptor supplied by an extension to match one declaration
exactly. Map each contribution kind to one stable capability name for preflight;
the producer and verifier must use the same function rather than duplicating a
string table. `ExtensionPreflight` reads declarations only from the manifest;
there is no second registration argument.

`PreflightReport` contains sorted warnings and a sorted `validated_extensions`
vector.

- [x] **Step 4: Run tests and verify pass**

Run: `cargo test -p forge-extension-api --test preflight`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/extensions/forge-extension-api/src crates/extensions/forge-extension-api/tests/preflight.rs
git commit -m "feat: validate extension contributions before startup"
```

### Task 4: Separate Core Modules From Optional Business Extensions

**Files:**
- Move: `crates/plugins/forge-plugin-system` → `crates/capabilities/forge-module-system`
- Move: `crates/plugins/forge-plugin-task` → `crates/capabilities/forge-module-task`
- Move: `crates/plugins/forge-plugin-storage` → `crates/capabilities/forge-module-storage`
- Move: `crates/plugins/forge-plugin-api` → `crates/extensions/forge-extension-api`
- Move: `apps/forge-admin/plugins/forge-plugin-orders` → `apps/forge-admin/extensions/forge-module-orders`
- Move: `apps/forge-admin/plugins/forge-plugin-crm` → `apps/forge-admin/extensions/forge-module-crm`
- Create: `crates/extensions/forge-extension-host/Cargo.toml`
- Create: `crates/extensions/forge-extension-host/src/lib.rs`
- Create: `crates/extensions/forge-extension-host/src/catalog.rs`
- Create: `crates/extensions/forge-extension-host/tests/extension_host.rs`
- Modify: `crates/extensions/forge-extension-api/src/lib.rs`
- Delete: `crates/extensions/forge-extension-api/src/builder.rs`
- Delete: `crates/extensions/forge-extension-api/tests/plugin_preflight.rs`
- Create: `crates/capabilities/README.md`
- Create: `crates/extensions/README.md`
- Create: `apps/forge-admin/extensions/README.md`
- Modify: `crates/README.md`
- Delete: `crates/plugins/README.md`
- Modify: `crates/capabilities/forge-module-system/src/lib.rs`
- Modify: `crates/capabilities/forge-module-task/src/lib.rs`
- Modify: `crates/capabilities/forge-module-storage/src/lib.rs`
- Modify: `apps/forge-admin/extensions/forge-module-orders/src/lib.rs`
- Modify: `apps/forge-admin/extensions/forge-module-crm/src/lib.rs`
- Modify: `apps/forge-admin/server/src/main.rs`
- Modify: `apps/forge-admin/server/src/migrations.rs`
- Modify: `Cargo.toml`
- Modify: `docs/STANDARDS.md`
- Modify: `docs/ARCHITECTURE.md`
- Modify: `scripts/check-standards.ps1`
- Modify: `scripts/check-dep-edges.ps1`

**Interfaces:**
- Consumes: `ExtensionPreflight`, Kernel `Module`.
- Produces:
  - `trait Extension: Module { fn manifest(&self) -> ExtensionManifest; fn descriptors(&self) -> Vec<ContributionDescriptor>; }`
  - `ExtensionHost::new(platform_version: PlatformVersion)`
  - `ExtensionHost::register(extension: Arc<dyn Extension>)`
  - `ExtensionHost::preflight() -> Result<ExtensionCatalog, PreflightError>`
  - `ExtensionCatalog::into_modules() -> Vec<Arc<dyn Module>>`

- [x] **Step 1: Write module/extension boundary tests**

Assert:

- `forge-kernel` has no reference to `Extension`, `ExtensionManifest`, or
  `forge-extension-api`.
- System, Task, and Storage compile and run as ordinary `Module` values.
- Orders and CRM implement `Extension` and are accepted only through
  `ExtensionHost`.
- An application with extension support disabled can assemble core modules
  without compiling Orders, CRM, or the extension host.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-extension-host --test extension_host`

Expected: FAIL because the extension host and moved crates do not exist.

- [x] **Step 3: Move capability and extension crates**

Perform the directory moves and update all `Cargo.toml` workspace members,
workspace dependencies, package names, source imports, descriptions, and scripts.
Update `STANDARDS` and `ARCHITECTURE` to make core `crates/capabilities` modules,
host `apps/forge-admin/extensions` business extensions, and optional
`crates/extensions` infrastructure the only permitted layout. Update structural
checks to forbid the superseded directories. Rebuild `forge-extension-api` around
`ExtensionId`, `ExtensionManifest`, typed descriptors, preflight, and the
`Extension` trait only. Delete `PluginManifest`, `PluginId`, `PluginModule`,
`AdminPluginBag`, `MigrationFragment`, old builder helpers, and plugin-specific
re-exports; none may survive under an extension-prefixed alias. Core capability
modules must not depend on `forge-extension-api`.

- [x] **Step 4: Implement the optional extension host**

`ExtensionHost` owns manifest preflight, verifies that each extension's typed
descriptors exactly match its manifest declarations, and returns validated
extensions as ordinary modules for host composition. A missing declaration, an
undeclared contribution, or a descriptor mismatch fails before migrations. The
Kernel remains unaware of the extension host.

- [x] **Step 5: Convert core capabilities to ordinary Modules**

Rename `SystemPlugin` → `SystemModule`, `TaskPlugin` → `TaskModule`, and
`StoragePlugin` → `StorageModule`. Register them with
`ModuleAppBuilder::module(...)`. Their IDs become `forge.module.system`,
`forge.module.task`, and `forge.module.storage`. Replace each `PLUGIN_ID`
constant with `MODULE_ID`. Remove plugin-bag registration and plugin-specific
metadata hooks; ordinary Module registration owns service setup. Plan 03 adds
Admin resources through the canonical `AdminRuntime`; this task adds no temporary
Admin adapter. Rename catalog/menu ownership from `plugin_id` to `owner_id` and
apply one immutable SQL migration that renames the columns and maps existing
`forge.plugin.*` owners to the final module IDs. Runtime queries and DTOs expose
only `owner_id`; no SQL view, alias, fallback query, or dual write remains.

- [x] **Step 6: Convert Orders and CRM to application extensions**

Rename the crates to `forge-module-orders` and `forge-module-crm`, replace each
`PLUGIN_ID` with `EXTENSION_ID`, implement `Extension`, and register them through
`ExtensionHost`. Their IDs are `forge.extension.orders` and
`forge.extension.crm`. Remove all `AdminPluginBag` construction.

- [x] **Step 7: Update Host composition**

Assemble core capability modules with `.module(...)`. Create `ExtensionHost`
only when the Host feature enables business extensions; preflight it, add its
returned modules to the builder, then run startup system checks over the combined
module graph before migrations or initialization. Cross-source route, resource,
menu, permission, and migration conflicts fail before side effects.

- [x] **Step 8: Run tests and reference build**

Run:

```bash
cargo test -p forge-extension-api -p forge-extension-host
cargo test -p forge-module-system -p forge-module-task -p forge-module-storage
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 9: Commit**

```bash
git add Cargo.toml crates apps/forge-admin docs
git commit -m "refactor: separate capabilities modules from extensions"
```

### Task 5: Add Process Roles

**Files:**
- Create: `crates/kernel/forge-kernel/src/runtime/role.rs`
- Create: `crates/kernel/forge-kernel/src/runtime/mod.rs`
- Modify: `crates/kernel/forge-kernel/src/lib.rs`
- Create: `crates/kernel/forge-kernel/tests/process_roles.rs`
- Create: `apps/forge-admin/server/src/runtime.rs`
- Modify: `apps/forge-admin/server/src/main.rs`
- Modify: `apps/forge-admin/server/src/config.rs`

**Interfaces:**
- Consumes: Tokio cancellation and Kernel lifecycle.
- Produces:
  - `ProcessRole { Api, Worker, Scheduler, ApiWorker, WorkerScheduler, All }`
  - `ProcessRole::from_str(&str) -> Result<Self, ProcessRoleError>`
  - `ProcessRole::starts_http() -> bool`
  - `ProcessRole::starts_workers() -> bool`
  - `ProcessRole::starts_scheduler() -> bool`
  - `RuntimeRolePlan { http: bool, workers: bool, scheduler: bool }`

- [x] **Step 1: Write role behavior tests**

```rust
#[test]
fn api_role_starts_only_http() {
    let plan = RuntimeRolePlan::for_role(ProcessRole::Api);
    assert!(plan.http);
    assert!(!plan.workers);
    assert!(!plan.scheduler);
}

#[test]
fn worker_scheduler_role_starts_no_http() {
    let plan = RuntimeRolePlan::for_role(ProcessRole::WorkerScheduler);
    assert!(!plan.http);
    assert!(plan.workers);
    assert!(plan.scheduler);
}
```

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-kernel --test process_roles`

Expected: FAIL.

- [x] **Step 3: Implement role parsing and plan**

Accept canonical strings `api`, `worker`, `scheduler`, `api+worker`,
`worker+scheduler`, `all`. Reject unknown strings with a list of valid values.

- [x] **Step 4: Extract host role orchestration**

Move worker spawn, scheduler spawn, HTTP server spawn, cancellation, and
readiness ownership from `main.rs` into `runtime.rs`. `main.rs` parses
`FORGE_PROCESS_ROLE`, defaults to `all`, and invokes one role plan.

When HTTP is disabled, do not bind a port. When workers are disabled, do not
create a worker heartbeat. When scheduler is disabled, do not enumerate
schedules.

- [x] **Step 5: Run focused tests and build**

Run:

```bash
cargo test -p forge-kernel --test process_roles
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 6: Add operational smoke commands**

Document and verify:

```bash
FORGE_PROCESS_ROLE=api cargo run -p forge-admin-server
FORGE_PROCESS_ROLE=worker cargo run -p forge-admin-server
```

Expected: API binds the configured address; Worker does not.

- [x] **Step 7: Commit**

```bash
git add crates/kernel/forge-kernel apps/forge-admin/server/src
git commit -m "feat: support api worker and scheduler process roles"
```

### Task 6: Add Route Metadata And OpenAPI Generation

**Files:**
- Modify: `crates/runtime/forge-web/src/router.rs`
- Modify: `crates/runtime/forge-web/src/openapi.rs`
- Create: `crates/contracts/forge-contracts/src/web/route_doc.rs`
- Modify: `crates/contracts/forge-contracts/src/web/mod.rs`
- Create: `crates/runtime/forge-web/tests/route_metadata.rs`
- Modify: `crates/extensions/forge-extension-api/src/contribution.rs`
- Modify: `apps/forge-admin/server/src/main.rs`

**Interfaces:**
- Consumes: Router, `ContributionDescriptor`, `PlatformVersion`.
- Produces:
  - `forge_contracts::web::RouteDoc`
  - `RouteDocBuilder`
  - `Router::documented_route(doc, handler)`
  - `OpenApiBuilder::build_checked(&Router) -> Result<Value, OpenApiError>`.

- [x] **Step 1: Write route metadata tests**

Test duplicate route paths, missing operation metadata, operation docs without
routes, unregistered response schemas, and required permission declarations.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-web --test route_metadata`

Expected: FAIL.

- [x] **Step 3: Add route documentation to the Web contract**

Document method, normalized path, operation ID, tags, summary, request schema,
response schemas, security, idempotency, and middleware requirements.

- [x] **Step 4: Make verified OpenAPI generation the only production path**

`build_checked` returns an error when route and documentation sets differ.
Provider/extension routes must contribute docs alongside route registration.

- [x] **Step 5: Replace hardcoded sample documentation**

Keep system operations in host code only when they are actually host-owned.
Move extension operations into extension contributions.

- [x] **Step 6: Run tests**

Run:

```bash
cargo test -p forge-web
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/runtime/forge-web crates/extensions/forge-extension-api apps/forge-admin/server/src/main.rs
git commit -m "feat: generate verified openapi from route metadata"
```

### Task 7: Add Typed Configuration And Secret Contracts

**Files:**
- Modify: `crates/kernel/forge-kernel/src/config/mod.rs`
- Create: `crates/runtime/forge-config/Cargo.toml`
- Create: `crates/runtime/forge-config/src/lib.rs`
- Create: `crates/runtime/forge-config/src/secret.rs`
- Create: `crates/runtime/forge-config/src/source.rs`
- Create: `crates/runtime/forge-config/tests/config.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: serde, JSON Schema, Kernel configuration.
- Produces:
  - `ConfigSource`
  - `SecretString`
  - `SecretProvider`
  - `ConfigSnapshot`
  - `ConfigSnapshot::validate_against(schema)`.

- [x] **Step 1: Write configuration tests**

Test source precedence, unknown critical fields, secret redaction, extension config
validation, and restart-required changes.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-config --test config`

Expected: FAIL.

- [x] **Step 3: Implement typed configuration loading**

Merge defaults, TOML, environment variables, secret provider, and development
CLI overrides in that order.

- [x] **Step 4: Implement secret safety**

`SecretString` must not implement `Debug`, `Display`, or `Serialize` in a way
that reveals its value. Expose an explicit `reveal()` method to trusted code.

- [x] **Step 5: Run tests**

Run: `cargo test -p forge-config`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add Cargo.toml crates/kernel/forge-kernel/src/config crates/runtime/forge-config
git commit -m "feat: add typed config and secret contracts"
```

### Task 8: Add The Initial Platform Testkit

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/testing/forge-testkit/Cargo.toml`
- Create: `crates/testing/forge-testkit/src/lib.rs`
- Create: `crates/testing/forge-testkit/src/app.rs`
- Create: `crates/testing/forge-testkit/src/time.rs`
- Create: `crates/testing/forge-testkit/src/trace.rs`
- Create: `crates/testing/forge-testkit/tests/testkit.rs`

**Interfaces:**
- Consumes: Kernel, Web, Data, Auth, Agent contracts as optional features.
- Produces:
  - `TestAppBuilder::new()`
  - `TestAppBuilder::module(impl Module)`
  - `TestAppBuilder::build() -> TestApp`
  - `TestClock::fixed(SystemTime)`
  - `TestClock::advance(Duration)`
  - `TestTrace::events()`

- [x] **Step 1: Write a failing minimal-app test**

Build a test module that records initialization and assert `TestApp::start`
returns a running app and `TestTrace` retains startup events.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-testkit --test testkit`

Expected: FAIL because the crate does not exist.

- [x] **Step 3: Implement the minimal testkit**

Do not duplicate test frameworks. Re-export existing in-memory providers from
runtime crates behind features.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-testkit`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/testing/forge-testkit
git commit -m "feat: add forge platform testkit"
```

### Task 9: Foundation Documentation And Checks

**Files:**
- Create: `docs/PLATFORM-CONTRACTS.md`
- Modify: `CHANGELOG.md`
- Modify: `scripts/check-dep-edges.ps1`
- Modify: `scripts/check-dep-edges.sh`
- Modify: `scripts/ci.sh`

**Interfaces:**
- Consumes: all previous foundation tasks.
- Produces: documented contract policy and dependency gates.

- [x] **Step 1: Add dependency checks**

Reject:

- `forge-contracts` depending on any Forge runtime/application crate.
- `forge-kernel` depending on adapters or applications.
- Contracts depending on database drivers or UI frameworks.
- `forge-extension-api` depending on `forge-admin-runtime`, `forge-data`,
  `forge-jobs`, `forge-agent`, or any application crate.

- [x] **Step 2: Document contract levels and extension API compatibility**

Copy exact stable/beta/experimental/internal rules from the design spec and link
to the manifest implementation.

- [x] **Step 3: Run all foundation gates**

Run:

```bash
cargo fmt --check
cargo test -p forge-contracts -p forge-extension-api -p forge-kernel -p forge-testkit
cargo check -p forge-admin-server
powershell -File scripts/check-dep-edges.ps1
```

Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add docs/PLATFORM-CONTRACTS.md CHANGELOG.md scripts
git commit -m "docs: publish forge contract and dependency policy"
```

