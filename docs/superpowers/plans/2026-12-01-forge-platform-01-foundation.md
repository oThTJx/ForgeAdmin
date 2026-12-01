# Forge Platform 01: Foundation, Plugins, and Process Roles Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Introduce stable platform contracts, a versioned plugin manifest, pre-side-effect validation, process roles, and the first platform testkit.

**Architecture:** Add a dependency-light `forge-contracts` crate, extend `forge-plugin-api` with manifests and a preflight registry, extend `forge-kernel` with process roles, and refactor the Forge Admin host startup into role-aware orchestration.

**Tech Stack:** Rust 1.85+, Tokio, semver, thiserror, serde, existing Forge Kernel and plugin crates.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- Public platform contracts are semver-versioned and classified Stable/Beta/Experimental/Internal.
- Unknown or undeclared authorization actions are denied.
- Plugin, route, menu, permission, migration, job, and schema conflicts fail before side effects.
- Temporal and Langfuse remain external systems behind adapters.
- Forge Admin must build and run after every task.
- Structural changes run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1`; update those checks when a superseded rule conflicts with this plan.

## Review Focus

- Two route contributions `/users/{id}` and `/users/{uid}` from different plugins must conflict.
- A manifest dependencies cycle must fail before plugin initialization.
- A plugin that declares only `route` capability cannot register a `resource`.
- API-only mode must not start a worker heartbeat or scheduler loop.
- A failed preflight must not apply a plugin migration or write a menu seed.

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
    `obs`, `web`, `workflow`.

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
Auth, Admin, Jobs, Agent, or application runtimes.

- [x] **Step 4: Run the test and verify it passes**

Run: `cargo test -p forge-contracts --test public_api`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/contracts/forge-contracts
git commit -m "feat: add stable platform contracts crate"
```

### Task 2: Add Plugin Manifest Types And Validation

**Files:**
- Modify: `crates/plugins/forge-plugin-api/Cargo.toml`
- Modify: `crates/plugins/forge-plugin-api/src/lib.rs`
- Create: `crates/plugins/forge-plugin-api/src/manifest.rs`
- Create: `crates/plugins/forge-plugin-api/tests/manifest.rs`

**Interfaces:**
- Consumes: `PlatformVersion`.
- Produces:
  - `PluginId::new(&str) -> Result<PluginId, ManifestError>`
  - `PluginManifest`
  - `PluginDependency`
  - `PluginKind { Native, Remote }`
  - `ApiVersionRange { minimum: PlatformVersion, maximum_exclusive: Option<PlatformVersion> }`
  - `ApiVersionRange::accepts(&PlatformVersion) -> bool`

- [x] **Step 1: Write manifest validation tests**

```rust
use forge_plugin_api::manifest::{
    ApiVersionRange, ManifestError, PluginId, PluginManifest,
};
use forge_contracts::PlatformVersion;

#[test]
fn plugin_ids_are_reverse_dns_and_stable() {
    assert!(PluginId::new("forge.plugin.orders").is_ok());
    assert!(matches!(
        PluginId::new("Orders"),
        Err(ManifestError::InvalidPluginId(_))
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
    let manifest = PluginManifest::native("forge.plugin.orders", "0.1.0");
    let json = serde_json::to_value(&manifest).expect("serialize");
    assert_eq!(json["schema_version"], "forge.plugin/v1");
    let decoded: PluginManifest = serde_json::from_value(json).expect("deserialize");
    assert_eq!(decoded.id.as_str(), "forge.plugin.orders");
}

#[test]
fn manifest_deserialization_rejects_invalid_plugin_id() {
    let mut json = serde_json::to_value(PluginManifest::native(
        "forge.plugin.orders",
        "0.1.0",
    ))
    .unwrap();
    json["id"] = serde_json::json!("Orders");
    assert!(serde_json::from_value::<PluginManifest>(json).is_err());
}
```

- [x] **Step 2: Run the tests and verify they fail**

Run: `cargo test -p forge-plugin-api --test manifest`

Expected: FAIL because the manifest module and types do not exist.

- [x] **Step 3: Implement manifest types**

Use the `semver` crate for plugin version and dependency constraints. Use
`#[serde(deny_unknown_fields)]` for the manifest envelope. Validate:

- Plugin ID has at least three dot-separated components.
- Plugin ID components contain only lowercase ASCII letters, digits, and `-`.
- Plugin version is valid semver.
- Deserialization revalidates plugin IDs and versions rather than trusting JSON.
- API range is non-empty.
- Native manifests have no endpoint.
- Remote manifests require an endpoint.

- [x] **Step 4: Run the tests and verify they pass**

Run: `cargo test -p forge-plugin-api --test manifest`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/plugins/forge-plugin-api/Cargo.toml crates/plugins/forge-plugin-api/src crates/plugins/forge-plugin-api/tests/manifest.rs
git commit -m "feat: add versioned plugin manifest"
```

### Task 3: Add Contribution Descriptors And Preflight Validation

**Files:**
- Create: `crates/plugins/forge-plugin-api/src/contribution.rs`
- Create: `crates/plugins/forge-plugin-api/src/preflight.rs`
- Modify: `crates/plugins/forge-plugin-api/src/lib.rs`
- Create: `crates/plugins/forge-plugin-api/tests/preflight.rs`

**Interfaces:**
- Consumes: `PluginManifest`, `PluginId`.
- Produces:
  - `ContributionKind { Route, Resource, Permission, Menu, Migration, Job, Event, HealthCheck, OpenApi, Cli }`
  - `ContributionDescriptor { owner: PluginId, kind: ContributionKind, key: String, schema_version: u32 }`
  - `PluginPreflight::new(platform_version: PlatformVersion)`
  - `PluginPreflight::register(&mut self, manifest: PluginManifest, contributions: Vec<ContributionDescriptor>) -> Result<(), PreflightError>`
  - `PluginPreflight::validate(&self) -> Result<PreflightReport, PreflightError>`

- [x] **Step 1: Write conflict tests**

```rust
#[test]
fn normalized_route_params_conflict() {
    let mut check = PluginPreflight::new(PlatformVersion::new(1, 0, 0));
    check
        .register(
            PluginManifest::native("forge.plugin.a", "0.1.0"),
            vec![ContributionDescriptor::route("GET", "/users/{id}")],
        )
        .unwrap();
    check
        .register(
            PluginManifest::native("forge.plugin.b", "0.1.0"),
            vec![ContributionDescriptor::route("GET", "/users/{uid}")],
        )
        .unwrap();
    assert!(matches!(
        check.validate(),
        Err(PreflightError::DuplicateContribution { .. })
    ));
}

#[test]
fn undeclared_capability_is_rejected() {
    let mut manifest = PluginManifest::native("forge.plugin.a", "0.1.0");
    manifest.capabilities = vec!["health".into()];
    let mut check = PluginPreflight::new(PlatformVersion::new(1, 0, 0));
    assert!(matches!(
        check.register(
            manifest,
            vec![ContributionDescriptor::resource("orders")]
        ),
        Err(PreflightError::UndeclaredCapability { .. })
    ));
}
```

- [x] **Step 2: Run tests and verify failure**

Run: `cargo test -p forge-plugin-api --test preflight`

Expected: FAIL because preflight types do not exist.

- [x] **Step 3: Implement deterministic validation**

Use `BTreeMap`/`BTreeSet` for stable diagnostics. Normalize route parameters to
`{}`. Validate duplicate plugin IDs, dependency cycles, missing required
dependencies, incompatible API versions, duplicate contribution kind/key,
duplicate permission/menu/migration/job keys, and undeclared capabilities.

`PreflightReport` contains sorted warnings and a sorted `validated_plugins`
vector.

- [x] **Step 4: Run tests and verify pass**

Run: `cargo test -p forge-plugin-api --test preflight`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/plugins/forge-plugin-api/src crates/plugins/forge-plugin-api/tests/preflight.rs
git commit -m "feat: validate plugin contributions before startup"
```

### Task 4: Integrate PluginCatalog Preflight Before Registration

**Files:**
- Modify: `crates/plugins/forge-plugin-api/src/lib.rs`
- Modify: `crates/plugins/forge-plugin-system/src/lib.rs`
- Modify: `crates/plugins/forge-plugin-task/src/lib.rs`
- Modify: `crates/plugins/forge-plugin-storage/src/lib.rs`
- Modify: `apps/forge-admin/plugins/forge-plugin-orders/src/lib.rs`
- Modify: `apps/forge-admin/plugins/forge-plugin-crm/src/lib.rs`
- Modify: `apps/forge-admin/server/src/main.rs`
- Create: `crates/plugins/forge-plugin-api/tests/plugin_preflight.rs`

**Interfaces:**
- Consumes: `PluginPreflight`, Kernel `Module`.
- Produces:
  - `trait PluginModule: Module { fn manifest(&self) -> PluginManifest; fn descriptors(&self) -> Vec<ContributionDescriptor>; }`
  - `ModuleAppBuilder::plugin(plugin: impl PluginModule)`
  - `PluginCatalog`
  - `AdminPluginBag::push_contribution(ContributionDescriptor)`
  - `AdminPluginBag::contribution_descriptors() -> Vec<ContributionDescriptor>`

- [x] **Step 1: Write the failing bag integration test**

Use two `PluginModule` test implementations that declare duplicate menu ID
`"shared"` and assert `ModuleAppBuilder::build()` returns
`DuplicateContribution` before either module's `register` method is called.

Add a second test where the manifest declares one route but `register` supplies
two; assert `ContributionMismatch` and no initialization.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-plugin-api --test plugin_preflight`

Expected: FAIL.

- [x] **Step 3: Implement plugin catalog and descriptor projection**

Store manifests in a `PluginCatalog` owned by `ModuleAppBuilder`. Validate the
catalog before `Module::register` can run. `PluginModule::descriptors` is a pure
metadata method; `register` must match those declarations and may not perform
network, database, filesystem, migration, or menu-seeding side effects.
After registration, compare actual `AdminPluginBag` descriptors with the
declared set and fail on missing or extra contributions.

- [x] **Step 4: Register manifests in all core and sample plugins**

Use stable IDs:

- `forge.plugin.system`
- `forge.plugin.task`
- `forge.plugin.storage`
- `forge.plugin.orders`
- `forge.plugin.crm`

Each manifest declares exactly the capabilities its contributions use.

- [x] **Step 5: Move all plugin modules to `PluginModule`**

Convert System, Task, Storage, Orders, and CRM to `PluginModule` and register
them with `.plugin(...)`. `ModuleAppBuilder::build()` runs manifest and
descriptor preflight before `register_all`. The host then continues with
migrations and initialization only after a successful preflight report.

- [x] **Step 6: Run tests and reference build**

Run:

```bash
cargo test -p forge-plugin-api
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/plugins apps/forge-admin/plugins apps/forge-admin/server/src/main.rs
git commit -m "feat: preflight plugin manifests before host side effects"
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
- Modify: `crates/plugins/forge-plugin-api/src/contribution.rs`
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
Provider/plugin routes must contribute docs alongside route registration.

- [x] **Step 5: Replace hardcoded sample documentation**

Keep system operations in host code only when they are actually host-owned.
Move plugin operations into plugin contributions.

- [x] **Step 6: Run tests**

Run:

```bash
cargo test -p forge-web
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/runtime/forge-web crates/plugins/forge-plugin-api apps/forge-admin/server/src/main.rs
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

Test source precedence, unknown critical fields, secret redaction, plugin config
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
- `forge-plugin-api` depending on `forge-admin-runtime`, `forge-data`,
  `forge-jobs`, `forge-agent`, or any application crate.

- [x] **Step 2: Document contract levels and plugin API compatibility**

Copy exact stable/beta/experimental/internal rules from the design spec and link
to the manifest implementation.

- [x] **Step 3: Run all foundation gates**

Run:

```bash
cargo fmt --check
cargo test -p forge-contracts -p forge-plugin-api -p forge-kernel -p forge-testkit
cargo check -p forge-admin-server
powershell -File scripts/check-dep-edges.ps1
```

Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add docs/PLATFORM-CONTRACTS.md CHANGELOG.md scripts
git commit -m "docs: publish forge contract and dependency policy"
```

