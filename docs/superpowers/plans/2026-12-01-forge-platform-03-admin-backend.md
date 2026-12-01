# Forge Platform 03: Admin Specification and Backend Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the minimal resource definition with a complete Admin specification supporting fields, views, relations, actions, metadata, Refine-compatible CRUD, and generated frontend artifacts.

**Architecture:** Define versioned Admin contracts in the Admin runtime, adapt existing providers to those contracts, generate a canonical schema artifact, and migrate every first-party capability module and business extension before removing compatibility shims.

**Tech Stack:** Rust 1.85+, serde, JSON Schema, Axum-independent Admin contracts, SQLx, existing Refine/Admin UI semantics.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- Admin metadata is the single source of truth for backend behavior and generated frontend types.
- Unknown fields are rejected on writes and removed on reads.
- Actions are denied unless they declare permission and access rules.
- Relation expansion is explicit and must avoid row-by-row N+1 loading.
- Existing Forge Admin routes remain available through a versioned compatibility layer until all shells migrate.
- Forge Admin must build and run after every task.

## Review Focus

- A hidden field referenced by a form schema or filter receives the same denial as a direct API request.
- A relation target is absent or points to a resource with incompatible keys; startup fails.
- A custom action is visible but inaccessible, or executable without permission; backend enforcement wins.
- A list request with five relations causes one batched query per relation, not one query per record.
- A generated schema artifact changes without its checksum or migration note changing.

---

### Task 1: Define AdminResourceSpec V1

**Files:**
- Create: `crates/contracts/forge-contracts/src/admin/spec.rs`
- Create: `crates/contracts/forge-contracts/src/admin/field.rs`
- Create: `crates/contracts/forge-contracts/src/admin/view.rs`
- Create: `crates/contracts/forge-contracts/src/admin/relation.rs`
- Create: `crates/contracts/forge-contracts/src/admin/action.rs`
- Create: `crates/contracts/forge-contracts/src/admin/validation.rs`
- Modify: `crates/contracts/forge-contracts/src/admin/mod.rs`
- Modify: `crates/runtime/forge-admin-runtime/Cargo.toml`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`
- Create: `crates/contracts/forge-contracts/tests/admin_spec.rs`

**Interfaces:**
- Consumes: `ResourceDefinition`, `FilterExpr`, authorization permission types.
- Produces:
  - `ADMIN_SPEC_VERSION: u32`
  - `AdminResourceSpec`
  - `FieldSpec`, `FieldKind`, `FieldVisibility`
  - `ViewSpec`
  - `SavedViewSpec`
  - `RelationSpec`, `RelationKind`
  - `ActionSpec`, `ActionKind`
  - `AdminSpecError`
  - `AdminResourceSpec::validate()`.

- [ ] **Step 1: Write spec validation tests**

```rust
#[test]
fn rejects_duplicate_field_keys() {
    let spec = AdminResourceSpec::new("orders", "orders.access")
        .field(FieldSpec::text("title"))
        .field(FieldSpec::text("title"));
    assert!(matches!(
        spec.validate(),
        Err(AdminSpecError::DuplicateField(key)) if key == "title"
    ));
}

#[test]
fn rejects_relation_to_unknown_resource() {
    let spec = AdminResourceSpec::new("orders", "orders.access")
        .relation(RelationSpec::belongs_to("customer_id", "customers", "id"));
    assert!(matches!(
        spec.validate_in(&BTreeSet::from(["orders".to_string()])),
        Err(AdminSpecError::UnknownResource(resource)) if resource == "customers"
    ));
}

#[test]
fn action_requires_permission_and_scope_rule() {
    let action = ActionSpec::record("refund");
    assert!(matches!(
        action.validate(),
        Err(AdminSpecError::MissingActionPermission(_))
    ));
}
```

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-contracts --test admin_spec`

Expected: FAIL because the spec types do not exist.

- [ ] **Step 3: Implement `AdminResourceSpec`**

The type contains stable resource ID, schema version, extension ID, localized
labels, identity, permissions, fields, scopes, views, filters, relations,
actions, capabilities, hooks, and migration references.

The public schema lives in `forge-contracts::admin`.
`forge-admin-runtime` re-exports it and adds only execution-specific types.

`FieldSpec` defines type, nullability, default, validation, list/form/detail
visibility, read/write permission, filter operators, sort/search/export/import
flags, editor hints, and localized labels.

- [ ] **Step 4: Implement deterministic validation**

Validate duplicate field keys, unsafe field identifiers, unknown relation
targets, action permissions, duplicate action names, invalid defaults, duplicate
filter keys, and invalid view references.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-contracts --test admin_spec`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/contracts/forge-contracts/src/admin crates/contracts/forge-contracts/tests/admin_spec.rs crates/runtime/forge-admin-runtime/src/lib.rs
git commit -m "feat: define versioned admin resource specification"
```

### Task 2: Adapt Resource Registry And Compatibility Layer

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/resource.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/policy.rs`
- Modify: `crates/extensions/forge-extension-api/Cargo.toml`
- Modify: `crates/extensions/forge-extension-api/src/lib.rs`
- Create: `crates/runtime/forge-admin-runtime/src/compat.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/admin_compat.rs`

**Interfaces:**
- Consumes: `AdminResourceSpec`.
- Produces:
  - `forge_contracts::admin::{AdminResult, AdminContractError, AdminPolicy, ResourceDataProvider, ResourceDefinition, AuditEntry, AuditFilter, AuditSink}`
  - `AdminRuntime::register_spec(spec, provider) -> AdminResult<()>`
  - `AdminRuntime::spec(&str) -> AdminResult<&AdminResourceSpec>`
  - `ResourceDefinition::from_spec(&AdminResourceSpec) -> ResourceDefinition`
  - compatibility access to existing `register(ResourceDefinition, provider)`.

- [ ] **Step 1: Write compatibility tests**

Assert:

- an old `ResourceDefinition` can be represented as an Admin spec.
- a new spec can supply the legacy definition used by old HTTP handlers.
- registering both the same resource ID fails.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test admin_compat`

Expected: FAIL.

- [ ] **Step 3: Implement one authoritative registry**

Store `AdminResourceSpec` in `AdminRuntime`; derive legacy fields/actions from
the spec. Do not maintain independent duplicate registries.

Move `ResourceDataProvider`, `AdminPolicy`, `ResourceDefinition`, Admin errors,
audit contracts, admin command/query DTOs, and stable Admin contributions to
`forge-contracts::admin`. `forge-admin-runtime` re-exports them for compatibility
and converts them to its rich runtime error where needed.
Remove `forge-extension-api`'s direct dependency on `forge-admin-runtime`; it
depends on `forge-contracts` instead.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-admin-runtime --test admin_compat`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime/src crates/runtime/forge-admin-runtime/tests/admin_compat.rs
git commit -m "feat: move admin registry to resource specs"
```

### Task 3: Add Field, View, And Filter Validation

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/validation.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/policy.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/xlsx.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/spec_field_enforcement.rs`

**Interfaces:**
- Consumes: `FieldSpec`, `FieldVisibility`.
- Produces:
  - `validate_create(spec, principal, data) -> AdminResult<Value>`
  - `validate_update(spec, principal, before, patch) -> AdminResult<Value>`
  - `project_for_view(spec, principal, record, ViewKind) -> Record`
  - `validate_filter(spec, principal, FilterExpr) -> AdminResult<FilterExpr>`.

- [ ] **Step 1: Write enforcement tests**

Test:

- create rejects unknown and read-only fields.
- edit preserves hidden fields not supplied by the client.
- hidden fields cannot be filtered, sorted, searched, exported, imported, or
  projected in detail.
- form-only fields do not appear in list export.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test spec_field_enforcement`

Expected: FAIL.

- [ ] **Step 3: Implement view-aware projection**

Centralize `ViewKind::{List,Create,Edit,Detail,Export,Import}` and apply the
same policy for generated and custom actions.

- [ ] **Step 4: Run tests**

Run:

```bash
cargo test -p forge-admin-runtime --test spec_field_enforcement
cargo test -p forge-admin-runtime --test xlsx_roundtrip
```

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime
git commit -m "feat: enforce admin field and view semantics"
```

### Task 4: Add Relation Loading And Relation CRUD

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/relation.rs`
- Create: `crates/runtime/forge-admin-runtime/src/relation_http.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/sql.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/relations.rs`

**Interfaces:**
- Consumes: `RelationSpec`, provider contracts.
- Produces:
  - `RelationDataProvider`
  - `RelationLoadPlan`
  - `GET {resource}/{id}/{relation}`
  - `POST {resource}/{id}/{relation}`
  - `PATCH {resource}/{id}/{relation}/{related_id}`
  - `DELETE {resource}/{id}/{relation}/{related_id}` when declared.

- [ ] **Step 1: Write relation behavior tests**

Test:

- belongs-to labels load in one batched query for a list page.
- has-many pagination applies authorization to related records.
- relation writes require both parent and child permissions.
- unauthorized parent IDs are indistinguishable from missing IDs.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test relations`

Expected: FAIL.

- [ ] **Step 3: Implement batch relation loading**

Add `load_relations(&mut Vec<Record>, &[RelationLoadPlan])` to providers. The
memory provider may remain simple; the PostgreSQL provider must generate a
set-based query or bounded batched query.

- [ ] **Step 4: Implement relation HTTP routes**

Mount routes only for declared writable relations. Include OpenAPI metadata and
authorization obligations.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-admin-runtime --test relations`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/runtime/forge-admin-runtime
git commit -m "feat: add typed admin relations"
```

### Task 5: Add Record, Bulk, And Page Actions

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/action.rs`
- Create: `crates/runtime/forge-admin-runtime/src/action_http.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/audit.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/actions.rs`

**Interfaces:**
- Consumes: `ActionSpec`, UnitOfWork, idempotency, audit.
- Produces:
  - `ActionHandler`
  - `ActionContext`
  - `ActionOutcome`
  - `POST {resource}/{id}/actions/{action}`
  - `POST {resource}/actions/{action}`
  - `POST {resource}/bulk-actions/{action}`.

- [ ] **Step 1: Write action tests**

Test:

- action without permission is denied.
- visible-but-inaccessible action remains hidden in metadata.
- record action receives only authorized input fields.
- bulk action runs selected records through per-record authorization.
- mandatory audit failure rolls back the action transaction.
- duplicate idempotency key returns the original result.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test actions`

Expected: FAIL.

- [ ] **Step 3: Implement action execution**

Use `UnitOfWork` for actions that declare transactionality. Invoke an
idempotency barrier before execution when declared. Persist audit in the same
transaction.

- [ ] **Step 4: Implement route and metadata generation**

Actions appear in Admin metadata only when visible. Backend endpoint execution
always rechecks accessibility.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-admin-runtime --test actions`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/runtime/forge-admin-runtime
git commit -m "feat: add secured admin actions"
```

### Task 6: Add Admin Metadata Endpoints

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/meta.rs`
- Create: `crates/runtime/forge-admin-runtime/src/meta_http.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/meta.rs`

**Interfaces:**
- Consumes: `AdminResourceSpec`, authorization.
- Produces:
  - `AdminMetaDocument`
  - `AdminMetaResource`
  - `AdminMeta::build(principal, resources) -> AdminMetaDocument`
  - `GET /admin/meta`
  - `GET /admin/meta/resources`
  - `GET /admin/meta/resources/{id}`.

- [ ] **Step 1: Write metadata tests**

Assert:

- resources without access do not appear.
- hidden fields do not appear in views, filters, imports, or actions.
- actions include `visible` and `accessible` state.
- relation target metadata is omitted when the caller cannot access the target.
- response includes `schema_version` and checksum.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test meta`

Expected: FAIL.

- [ ] **Step 3: Implement metadata projection**

Build metadata from the same `AdminResourceSpec` and authorization path as CRUD.
Do not expose storage column names unless they are stable public fields.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-admin-runtime --test meta`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime
git commit -m "feat: expose authorized admin metadata"
```

### Task 7: Add Saved Views

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/saved_view.rs`
- Create: `crates/runtime/forge-admin-runtime/src/saved_view_http.rs`
- Create: `crates/capabilities/forge-admin-system/src/saved_views.rs`
- Create: `crates/capabilities/forge-admin-system/tests/saved_views.rs`
- Modify: `crates/capabilities/forge-admin-system/src/lib.rs`
- Modify: `crates/capabilities/forge-admin-system/src/pg_catalog.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`

**Interfaces:**
- Consumes: `SavedViewSpec`, Admin query schema, principal identity.
- Produces:
  - `SavedView`
  - `SavedViewStore`
  - `GET /admin/saved-views?resource={id}`
  - `POST /admin/saved-views`
  - `PATCH /admin/saved-views/{id}`
  - `DELETE /admin/saved-views/{id}`.

- [ ] **Step 1: Write saved-view tests**

Test:

- private views are isolated by actor.
- shared views require explicit scope.
- filter/sort fields are revalidated against current authorization.
- a view containing a now-hidden field fails projection safely.
- deleting a resource removes or invalidates its saved views.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-system --test saved_views`

Expected: FAIL.

- [ ] **Step 3: Implement storage and endpoints**

Store resource ID, name, owner, visibility, query payload, schema version, and
timestamps. Do not persist raw SQL.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-admin-system --test saved_views`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime crates/capabilities/forge-admin-system
git commit -m "feat: add authorized admin saved views"
```

### Task 8: Export Canonical Admin Schema

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/schema_export.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/schema_export.rs`
- Create: `apps/forge-admin/server/src/bin/export-admin-schema.rs`
- Modify: `apps/forge-admin/server/Cargo.toml`
- Create: `packages/admin-spec/admin-schema.json`

**Interfaces:**
- Consumes: all registered `AdminResourceSpec`.
- Produces:
  - `AdminSchemaArtifact { schema_version, checksum, resources }`
  - `export_admin_schema(path) -> Result<(), AdminSpecError>`
  - `cargo run -p forge-admin-server --bin export-admin-schema -- <path>`.

- [ ] **Step 1: Write deterministic export tests**

Assert stable JSON ordering, checksum stability for unchanged specs, and
checksum change after a field description change.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test schema_export`

Expected: FAIL.

- [ ] **Step 3: Implement schema export**

Use sorted resources and fields. Include extension, schema, permission, view,
relation, action, and i18n data. Exclude secrets and runtime-only handlers.

- [ ] **Step 4: Generate the reference artifact**

Run: `cargo run -p forge-admin-server --bin export-admin-schema -- packages/admin-spec/admin-schema.json`

Expected: `packages/admin-spec/admin-schema.json` is created.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-admin-runtime --test schema_export`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/runtime/forge-admin-runtime apps/forge-admin/server packages/admin-spec
git commit -m "feat: export canonical admin schema"
```

### Task 9: Migrate First-Party Resources

**Files:**
- Modify: `crates/capabilities/forge-admin-system/src/lib.rs`
- Modify: `crates/capabilities/forge-admin-task/src/lib.rs`
- Modify: `crates/capabilities/forge-admin-storage/src/lib.rs`
- Modify: `apps/forge-admin/modules/forge-admin-orders/src/lib.rs`
- Modify: `apps/forge-admin/modules/forge-admin-crm/src/lib.rs`
- Modify: `apps/forge-admin/server/src/main.rs`
- Modify: `apps/forge-admin/server/src/openapi_catalog.rs`
- Create: `apps/forge-admin/server/tests/admin_spec_coverage.rs`

**Interfaces:**
- Consumes: `AdminResourceSpec`.
- Produces: every built-in resource registered through a complete spec.

- [ ] **Step 1: Write coverage tests**

For every enabled host resource, assert fields have types, permissions, view
visibility, default actions, and OpenAPI coverage.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-server --test admin_spec_coverage`

Expected: FAIL for resources still on the legacy definition.

- [ ] **Step 3: Convert system resources**

Convert users, roles, menus, departments, dictionaries, parameters, login logs,
audit, sessions, notifications, and monitor resources.

- [ ] **Step 4: Convert task, storage, orders, and CRM resources**

Declare relations:

- users -> department/roles.
- CRM customers -> contacts/opportunities/activities.
- products/opportunities -> customer.
- task schedules -> registered job definitions through their stable `job` name.

- [ ] **Step 5: Replace hardcoded OpenAPI business entries**

Generate CRUD OpenAPI operations from Admin specs so the host no longer lists
orders/CRM resources by name.

- [ ] **Step 6: Run tests and reference build**

Run:

```bash
cargo test -p forge-admin-server --features orders,crm --test admin_spec_coverage
cargo test -p forge-admin-runtime
cargo test -p forge-admin-system -p forge-admin-task -p forge-admin-storage
```

Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/capabilities apps/forge-admin
git commit -m "refactor: migrate builtins to admin resource specs"
```

### Task 10: Admin Backend Milestone Verification

**Files:**
- Modify: `CHANGELOG.md`
- Modify: `docs/STABILITY.md`
- Modify: `scripts/ci.sh`

**Interfaces:**
- Consumes: Tasks 1-9.
- Produces: stable Admin schema and compatibility policy.

- [ ] **Step 1: Document Admin spec as Stable v1**

Document field/view/relation/action compatibility and deprecation policy.

- [ ] **Step 2: Add schema drift gate**

CI fails if regenerated `packages/admin-spec/admin-schema.json` differs from the
committed artifact without an accompanying checksum update.

- [ ] **Step 3: Run milestone checks**

Run:

```bash
cargo test -p forge-admin-runtime -p forge-admin-server --features orders,crm
cargo run -p forge-admin-server --bin export-admin-schema -- packages/admin-spec/admin-schema.next.json
git diff --exit-code -- packages/admin-spec/admin-schema.json
```

Expected: tests PASS and schema export is deterministic.

- [ ] **Step 4: Commit**

```bash
git add CHANGELOG.md docs/STABILITY.md scripts/ci.sh
git commit -m "docs: publish stable admin specification"
```




