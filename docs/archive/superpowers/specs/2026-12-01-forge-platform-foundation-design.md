> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Platform Foundation Design

- **Status:** Approved
- **Date:** 2026-12-01
- **Owner:** Forge maintainers
- **Scope:** Platform architecture, public contracts, repository structure, runtime capabilities, migration strategy
- **Supersedes when approved:** Existing architectural constraints that conflict with this design

## 1. Executive Summary

Forge should become a Rust application platform for building secure multi-tenant
administrative products, durable background processing, and tool-using agent
applications. It should not be a single monolithic admin product with framework
capabilities attached around it.

The platform will be organized around four products of the design:

1. **Stable contracts** that define semantics without choosing a transport,
   database, UI toolkit, model provider, or workflow engine.
2. **Reference runtimes** that implement those contracts with production-grade
   defaults.
3. **Adapters** that connect contracts to Axum, SQLx/PostgreSQL, Redis, OIDC,
   Rig, Temporal, OTLP, and other external systems.
4. **An extension and product ecosystem** composed from typed extensions, a
   canonical Admin specification, and thin UI shells.

Forge Admin remains the reference product, but it must exercise the public
platform contracts instead of relying on host-specific knowledge of sample
business resources.

The most important architectural changes are:

- Replace the narrow contribution bag with a versioned extension manifest and
  typed capability contracts.
- Replace the minimal Admin resource model with a complete, canonical Admin
  specification shared by backend and frontend.
- Replace five copied frontend implementations with one shared Admin SDK and
  thin React/Vue shell adapters.
- Add process roles so API, Worker, and Scheduler can scale independently.
- Upgrade the data model from flat string filters to a typed query plan with
  relations, scopes, projection, and transactional unit-of-work semantics.
- Replace the prototype Agent runner with a versioned `AgentRun` state machine
  supporting model calls, tools, approvals, guardrails, cancellation, resume,
  and tracing.
- Adopt Rig as the first Agent implementation candidate rather than
  reimplementing the LLM/tool loop from scratch.
- Treat Temporal and Langfuse as external workflow and observability systems.
- Add startup system checks, conformance suites, extension test kits, and
  generated contract artifacts.

## 2. Intent And Why

Forge currently demonstrates many valuable capabilities:

- Compile-time module composition.
- A module dependency DAG.
- Deterministic startup and shutdown.
- Reverse-order rollback.
- Explicit permission codes.
- Default-deny undeclared actions.
- Row and field scopes.
- Soft delete, optimistic locking, import/export, audit, jobs, schedules, and
  health endpoints.
- A working Admin product with multiple frontend visual directions.

Those capabilities make it a credible product scaffold. They do not yet make it
a platform foundation.

As a foundation, Forge must support applications that differ from Forge Admin
substantially:

- A customer portal that uses only Web, Auth, Data, and Observability.
- A headless workflow service that uses Module, Jobs, Data, and Observability.
- An agent worker that uses Agent, Tools, Jobs, Data, and OTLP.
- A large administrative product with dozens of resources, relations, custom
  actions, tenant isolation, SSO, audit, saved views, and multiple UI shells.
- A third-party integration package that extends an existing runtime without
  modifying the host application.

This requires stable public contracts, explicit compatibility rules, reliable
upgrade paths, and tooling that lets an implementer understand failures before
they reach production.

## 3. Goals

### 3.1 Platform Goals

- Provide a small, I/O-free Kernel that composes modules, services,
  cancellation, configuration, startup, and shutdown.
- Publish stable, versioned contracts for Web, Data, Auth, Admin, Jobs, Agent,
  Observability, Storage, and Events.
- Support compile-time trusted extensions and an isolated extension mechanism for
  third-party extensions.
- Validate extensions, routes, resources, menus, permissions, schemas, and
  migrations before any side effect occurs.
- Allow applications to select capability sets through Cargo features,
  runtime modules, configuration, and process roles.

### 3.2 Admin Goals

- Make one canonical Admin specification the source of truth for API behavior,
  generated TypeScript types, forms, tables, filters, permissions, and
  navigation.
- Support first-class relations, custom actions, bulk actions, filters, saved
  views, import/export, audit, and field-level visibility.
- Maintain default-deny authorization and fail-closed field/record scope
  behavior.
- Support extensible React and Vue shells without copying the Admin runtime.
- Preserve a direct, non-schema-driven escape hatch for custom pages and
  handlers.

### 3.3 Data Goals

- Provide a typed, adapter-independent query plan.
- Support equality, comparison, set, null, substring, range, date, and boolean
  filters.
- Support sorting, projection, offset and cursor pagination, aggregates, and
  relation loading.
- Integrate authorization scope as a mandatory query obligation.
- Support transactional unit-of-work operations that include domain writes,
  audit, idempotency, and outbox records.
- Keep PostgreSQL as the production reference source of truth without turning
  Forge into a general-purpose ORM.

### 3.4 Authentication And Authorization Goals

- Support password, session, bearer token, API key, OIDC, and external identity
  providers.
- Support MFA without making it mandatory for applications that do not need it.
- Provide RBAC, ABAC scopes, row constraints, field masks, and explicit policy
  obligations.
- Return explainable authorization decisions with internal reason codes and
  safe external messages.
- Make session and permission invalidation authoritative and testable.

### 3.5 Jobs And Workflow Goals

- Provide unique jobs, priority, delayed execution, retries, leases, heartbeats,
  cancellation, dead letters, and tracing.
- Provide a transactional outbox.
- Define a workflow adapter boundary for Temporal or equivalent systems.
- Keep lightweight jobs usable without an external durable-workflow service.

### 3.6 Agent Goals

- Provide a model-independent Agent runtime with typed dependencies and output.
- Support tool calls, tool approvals, guardrails, handoffs/subagents, usage
  budgets, deadlines, cancellation, streaming events, memory, and checkpoints.
- Persist a self-contained, versioned run state that can resume in another
  process without the caller reconstructing history.
- Emit OTel-compatible Agent, Model, Tool, Guardrail, and Approval spans.
- Permit LangGraph-style graph orchestration as an optional layer rather than a
  mandatory core abstraction.

### 3.7 Observability Goals

- Provide a unified trace context across HTTP, Data, Auth, Jobs, Workflow,
  Agent, and external adapters.
- Support structured logs, metrics, traces, audit events, and access logs.
- Redact sensitive values before export.
- Preserve correlation identifiers from inbound requests through background
  work and external calls.

### 3.8 Developer Experience Goals

- Let a new application start from a small template and add capabilities
  without rebuilding the platform.
- Let an extension author compile, validate, test, package, and document an extension
  with a dedicated toolkit.
- Generate stable artifacts from contracts, not hand-maintained copies.
- Provide examples for minimal API, Admin, Worker, workflow, and Agent use.
- Make failures visible at build/startup time with actionable diagnostics.

## 4. Non-Goals

- Forge will not become a general-purpose ORM.
- Forge will not embed the Temporal server, its history service, or matching
  service.
- Forge will not embed a full Langfuse-compatible observability product.
- Forge will not require a single UI toolkit or a single frontend framework.
- Forge will not promise dynamic native Rust extension ABI compatibility.
- Forge will not make declarative Admin metadata the only way to build pages.
- Forge will not make generated code the only path to define business behavior.
- Forge will not expose arbitrary database connections to untrusted extensions.
- Forge will not merge workflows, agent graphs, observability, and job queues
  into one abstraction.

## 5. Anti-Goals

The following outcomes make the design a failure even if the software runs:

- A host application must know every business extension's route names and schemas.
- Five UI shells contain separate copies of the same Admin business logic.
- An extension can silently override another extension's route, menu, permission, or
  migration.
- A failed extension import or registration leaves a partially initialized system.
- Authorization can weaken when a resource omits a convention.
- Agent resume depends on a caller manually reconstructing completed steps.
- A database write can commit while its required audit record fails or is
  omitted.
- Adding a second API replica also starts a second scheduler and worker
  unintentionally.
- Upgrading Forge requires editing generated code or private internals.

## 6. Approaches Considered

### 6.1 Approach A: Platform-First, Contract-First Rebuild

Define stable platform contracts, move Forge Admin onto those contracts, and
rebuild the product surface around a canonical Admin specification and shared
frontend SDK.

**Advantages**

- Clear distinction between platform, product, and extensions.
- Best basis for third-party extensions and multiple products.
- Allows targeted refactors without preserving accidental product coupling.
- Enables conformance testing across adapters and extensions.
- Supports the broadest range of future applications.

**Costs**

- Requires significant upfront contract and migration work.
- Some current code will be replaced rather than improved.
- Requires a coordinated backend/frontend/product cutover with no parallel
  authority left after release.

### 6.2 Approach B: Product-Led Incremental Evolution

Keep Forge Admin as the center and extract contracts only when another consumer
needs them.

**Advantages**

- Lower immediate disruption.
- Faster delivery of product-visible improvements.

**Disadvantages**

- Product-specific assumptions leak into the platform.
- Contracts become accidental and harder to stabilize.
- Frontend and extension debt continue to grow.
- Existing ADR constraints remain embedded in code.

### 6.3 Approach C: All-in-One Platform Suite

Build the full platform, multiple frontend shells, compiled and remote extensions,
workflow engine, Agent graph runtime, and observability product in one program.

**Advantages**

- Broad capability coverage.
- Strong integrated out-of-box experience.

**Disadvantages**

- Excessive complexity and maintenance burden.
- Duplicates mature external infrastructure.
- Makes security and upgrade boundaries unclear.

### 6.4 Selected Approach

**Approach A: Platform-first, contract-first rebuild.**

This best matches the stated intent: Forge should be a foundation, may be
restructured, must use best practices, and must not be constrained by current
documentation. Forge Admin becomes the reference product and migration proof.
External systems remain adapters rather than embedded implementations.

## 7. Design Principles

1. **Contracts over implementations.** Public behavior is defined by typed
   contracts; adapters can change.
2. **Secure by default.** Undeclared actions are denied; missing scope
   conventions fail closed; untrusted extensions are isolated.
3. **Compile-time where possible, runtime where necessary.** Trusted extensions
   compile with the host; external extensions communicate through versioned
   protocols.
4. **One source of truth.** Routes, OpenAPI, permissions, Admin schema,
   frontend types, and tests derive from the same declarations.
5. **Progressive complexity.** A minimal API does not pay for Admin, Agent, or
   workflow dependencies.
6. **Explicit dependencies.** No hidden service locator, global singleton, or
   implicit extension discovery.
7. **Observable by default.** Every long-running operation has a correlation
   ID, trace, status, and failure context.
8. **Reversible operations.** Startup, migrations, and shutdown define rollback
   or recovery behavior.
9. **Stable escape hatches.** Custom routes and pages remain first-class.
10. **Conformance over convention alone.** Every adapter and extension type has a
    test kit that proves contract behavior.
11. **One authoritative implementation.** Replacing a contract is an atomic
    cutover to one model and one production path. Aliases, compatibility shims,
    fallback reads, dual writes, and parallel registries are not production
    architecture.

## 8. Target Architecture

```text
┌──────────────────────────────────────────────────────────────┐
│ Products                                                      │
│ Forge Admin · customer apps · headless services               │
├──────────────────────────────────────────────────────────────┤
│ Extensions                                                    │
│ compiled extensions · remote extensions · capability packages       │
├──────────────────────────────────────────────────────────────┤
│ Runtimes                                                      │
│ Web · Data · Auth · Admin · Jobs · Workflow · Agent · Obs     │
├──────────────────────────────────────────────────────────────┤
│ Stable Contracts                                              │
│ request/response · query · authz · Admin spec · run state     │
├──────────────────────────────────────────────────────────────┤
│ Kernel                                                        │
│ modules · DI · lifecycle · cancellation · config · process    │
├──────────────────────────────────────────────────────────────┤
│ Adapters                                                      │
│ Axum · SQLx/Postgres · Redis · OIDC · Rig · Temporal · OTLP   │
└──────────────────────────────────────────────────────────────┘
```

Dependency direction is downward:

- Products depend on extensions, runtimes, contracts, and Kernel.
- Extensions depend on contracts and Kernel. Trusted compiled extensions may
  additionally depend on explicitly public Host-facing runtime APIs; remote
  extensions use only the extension protocol and contracts.
- Runtimes depend on contracts and Kernel.
- Adapters implement contracts and may depend on third-party libraries.
- Contracts may depend on Kernel for shared identity and decision primitives,
  but not on a runtime, adapter, product, or UI package.
- Kernel depends only on foundational Rust libraries.
- No contract depends on a product or adapter.

## 9. Target Repository Structure

```text
crates/
  kernel/
    forge-kernel/
  contracts/
    forge-contracts/
      src/admin/
      src/agent/
      src/auth/
      src/data/
      src/events/
      src/jobs/
      src/obs/
      src/storage/
      src/web/
      src/workflow/
  runtime/
    forge-web/
    forge-data/
    forge-auth/
    forge-admin/
    forge-jobs/
    forge-workflow/
    forge-agent/
    forge-obs/
    forge-storage/
    forge-events/
  adapters/
    forge-web-axum/
    forge-data-postgres/
    forge-auth-oidc/
    forge-agent-rig/
    forge-workflow-temporal/
    forge-obs-otlp/
    forge-cache-redis/
  capabilities/
    forge-module-system/
    forge-module-task/
    forge-module-storage/
  extensions/
    forge-extension-api/
    forge-extension-host/
    forge-extension-remote/
  testing/
    forge-testkit/
    forge-conformance/
  tools/
    forge-cli/
  umbrella/
    forge/

packages/
  admin-spec/
  admin-core/
  admin-react/
  admin-vue/

apps/
  forge-admin/
    server/
    web/
    web-shadcn/
    web-vben/
    web-soybean/
    web-tailadmin/
    extensions/
      forge-module-orders/
      forge-module-crm/

references/
docs/
examples/
```

The exact crate count may be reduced when two crates have no meaningful
dependency separation. File decomposition must follow responsibility, not
create empty layers solely to match the diagram.

### 9.1 Contract Ownership

`forge-contracts` owns public request/response DTOs, resource and field schemas,
query plans, authorization outcomes, job descriptors, Agent run formats,
observability event schemas, storage object contracts, and stable
extension-facing traits. Domain runtime crates implement those contracts and
re-export their stable types for convenience.

`forge-extension-api` may depend on `forge-contracts`, `forge-kernel`, and
transport-neutral contract modules. It must not depend on Admin, Data, Jobs, or
Agent runtime implementation crates.

Kernel and core capability modules never depend on `forge-extension-api` or
`forge-extension-host`. Extension support is an application-host choice.

## 10. Contract And Versioning Model

### 10.1 Contract Levels

Every public item is classified as:

- **Stable:** semver compatibility guaranteed.
- **Beta:** usable, may change with migration notes.
- **Experimental:** no compatibility guarantee.
- **Internal:** not for external use.

Stable items use `#[non_exhaustive]` where adding fields is expected. Data
formats use explicit schema versions. Public error codes are stable identifiers,
while human-readable messages may change.

### 10.2 Extension API Version

Extensions declare a platform API range:

```text
forge-api >= 1.0, < 2.0
```

The host rejects incompatible extensions before registration. An extension cannot rely
on Rust ABI compatibility for remote deployment.

### 10.3 Schema Versions

The following artifacts carry independent versions:

- Extension manifest schema.
- Admin resource specification.
- Agent run-state format.
- Job envelope format.
- Query plan wire format.
- OpenTelemetry event schema.
- Migration manifest.

Unknown newer major versions fail closed. Older supported versions are loaded
through explicit migrations; defaults are not silently invented.

## 11. Kernel And Process Model

### 11.1 Kernel Responsibilities

The Kernel owns:

- Module IDs and descriptors.
- Required/optional dependency resolution.
- Deterministic topological ordering.
- Cycle and duplicate detection.
- Service registration.
- Typed contribution registration.
- Startup, rollback, cancellation, shutdown, and resource journaling.
- Process role selection.
- Configuration validation.

The Kernel does not own HTTP, databases, authentication, Admin semantics,
workflows, or model clients.

### 11.2 Process Roles

Forge defines:

```text
api
worker
scheduler
api+worker
worker+scheduler
all
```

Role behavior:

- `api` starts HTTP and readiness checks, but no background workers.
- `worker` starts job handlers and no public HTTP routes except optional
  operational endpoints.
- `scheduler` owns schedule evaluation and enqueueing.
- `all` is the development and single-process deployment mode.

Multiple roles can run in one process for development, but production
deployments can scale them independently.

### 11.3 Startup Phases

1. Parse configuration and secrets.
2. Build module descriptors and dependency graph.
3. Validate the core module graph and capability declarations.
4. If enabled, load extension manifests and extension descriptors.
5. Preflight extension compatibility and declared contributions.
6. Run system checks for core modules and extensions.
7. Plan migrations and validate ledger state.
8. Register core module services and pure metadata contributions.
9. Compare compiled extension declarations with contributions and register them.
10. Apply host, capability, and extension migrations.
11. Initialize modules in dependency order.
12. Start role-specific servers and workers.
13. Mark readiness true only when all required role checks pass.

Shutdown reverses module order, cancels workers, drains queues where possible,
flushes observability, releases resources, and marks readiness false before
stopping HTTP.

Module registration callbacks are pure metadata declarations. They may not
perform network access, database writes, migrations, menu seeding, or file
system mutation. Any side effect belongs in `initialize` or a later phase.

Core capability modules do not need an `ExtensionManifest`. The Extension host
is optional and only participates when the Host enables it.

## 12. Extension System

### 12.0 Module, Extension, And Remote Extension

Forge distinguishes three composition modes:

- **Module:** the only unit the Kernel knows. Core capabilities implement
  `Module` directly.
- **Extension:** a compiled business contribution with a versioned
  `ExtensionManifest`, compatibility rules, and declared contributions. The Host
  opts into the extension host and preflights extensions before registration.
- **Remote Extension:** an isolated Extension process using a versioned protocol.

A Cargo feature or optional built-in module is not an Extension. Forge does not
require the Extension system for applications that only use built-in modules.

### 12.1 Extension Kinds

The optional Host extension system supports:

- **Compiled extension:** a trusted Rust crate with a versioned manifest.
- **Remote extension:** isolated process communicating through versioned gRPC or
  HTTP.
- **WASM extension:** optional future extension point after a WIT/ABI contract is
  stable.

Forge must not promise a dynamically loaded native Rust `.so` ABI in the first
stable release.

### 12.2 Extension Manifest

```text
ExtensionManifest {
  schema_version: string
  id: reverse-dns string
  version: semver
  api_version: semver range
  display_name_i18n: map<string, string>
  description_i18n: map<string, string>
  license: SPDX expression
  kind: compiled | remote
  dependencies: ExtensionDependency[]
  optional_dependencies: ExtensionDependency[]
  capabilities: string[]
  config_schema: JSON Schema
  health_checks: HealthCheckDefinition[]
  contributions: ExtensionContributions
}
```

### 12.3 Typed Contributions

Extension contributions include:

- Routes.
- OpenAPI operations and schemas.
- Admin resources.
- Admin pages and navigation.
- Permissions.
- Menus.
- Record, bulk, and page actions.
- Migrations.
- Jobs and schedules.
- Domain event declarations and subscriptions.
- Health checks.
- CLI commands.
- Configuration defaults.

Every contribution identifies its owner and declared capability. An extension
cannot supply a contribution type it did not declare.

### 12.4 Validation And Conflict Rules

The following fail before side effects:

- Duplicate extension IDs.
- Missing required dependencies.
- Dependency cycles.
- Incompatible API ranges.
- Duplicate resource IDs.
- Duplicate permission codes.
- Duplicate route method plus normalized path.
- Duplicate menu IDs.
- Missing menu parents.
- Duplicate menu paths.
- Component keys not present in the target UI manifest.
- Migration version gaps or duplicate versions within one extension.
- Migration references to undeclared tables or capabilities.
- Duplicate job names.
- Duplicate schedule IDs.
- OpenAPI operations without routes or routes without documented public
  operations.
- Secret-like fields in config schemas.

### 12.5 Extension Isolation

Compiled extensions are trusted and receive compile-time typed contracts.

Remote extensions:

- Receive a scoped capability token.
- Authenticate with mTLS or signed scoped tokens; unsigned remote extensions are
  development-only.
- Present a signed manifest whose checksum is verified before activation.
- Include nonces and expiration in mutation requests to resist replay.
- Cannot connect directly to PostgreSQL.
- Access data through declared resource/query APIs.
- Have explicit resource, row, field, and action permissions.
- Export traces and health through the host protocol.
- Are cancelled and drained on shutdown.

## 13. Admin Specification

### 13.1 Canonical Schema

The Admin specification is defined by public DTOs in `forge-contracts::admin`,
used by the Admin runtime, and exported as a versioned JSON artifact. It is the
authority for both server behavior and generated frontend types.

```text
AdminResourceSpec {
  id: stable string
  version: integer
  owner_id: string
  labels: LocalizedText
  identity: ResourceIdentity
  permissions: ResourcePermissions
  fields: FieldSpec[]
  scopes: ScopeSpec[]
  views: ResourceViews
  filters: FilterSpec[]
  relations: RelationSpec[]
  actions: ActionSpec[]
  capabilities: ResourceCapabilities
  hooks: ResourceHookSpec[]
  migrations: MigrationReference[]
}
```

### 13.2 Field Specification

Each field defines:

- Stable key.
- Scalar or structured type.
- Nullability and default.
- Validation constraints.
- List, form, detail, filter, export, and import visibility.
- Read/write/field permissions.
- Searchability, sortability, and supported filter operators.
- Editor and renderer hints.
- Localized labels and descriptions.
- Storage mapping through a Data Provider.

Unknown fields are rejected on writes. Hidden fields are removed by projection.
Computed fields are read-only unless a server-side mutation explicitly owns
them.

### 13.3 Resource Views

Forge defines four generated views:

- List.
- Create.
- Edit.
- Detail/infolist.

Generated routes are optional per resource. Custom pages may replace any
generated page while reusing the same access checks and specification.

### 13.4 Relations

Supported relation kinds:

- Belongs to.
- Has one.
- Has many.
- Many to many.

Relations define:

- Target resource.
- Local and remote keys.
- Label field.
- Search fields.
- Read/write behavior.
- Nested CRUD capability.
- Authorization scope behavior.
- Pagination and selection limits.

Relation loading is explicit in the query plan. The frontend must not
accidentally trigger N+1 requests for every row.

### 13.5 Actions

Forge supports:

- Record action.
- Bulk action.
- Page action.

An action defines:

- Stable action name.
- Permission code.
- Input schema.
- Output schema.
- Record selection rule.
- Confirmation behavior.
- Visible and accessible predicates.
- Audit policy.
- Idempotency requirement.
- Transaction requirement.
- Handler.

Actions are denied unless they declare a permission and access rule.

### 13.6 Generated And Custom Pages

Generated pages cover standard CRUD.

Custom pages:

- Declare a stable component key.
- Declare a route.
- Declare permissions.
- Receive typed API clients.
- Can use arbitrary frontend code.

Metadata-driven pages must remain escapable. No frontend page is trapped inside
a low-code DSL.

### 13.7 Admin Metadata API

Forge exposes a read-only metadata endpoint:

```text
GET /admin/meta
GET /admin/meta/resources
GET /admin/meta/resources/{id}
```

Deployments that expose the API behind `/api` present these as
`/api/admin/meta...` through the same proxy rewrite used by other Forge Admin
routes. The runtime router uses the unprefixed paths.

The response is filtered by the current principal through field/resource access
rules. The metadata endpoint is not an online authoring system.

A generated schema snapshot is also available at build time. Product builds
must not require a running server to generate frontend types.

## 14. Frontend Architecture

### 14.1 Shared Packages

```text
packages/admin-spec   generated types, validators, schema hash
packages/admin-core   API client, auth, permissions, menu, resource runtime
packages/admin-react  React providers, tables, forms, page bindings
packages/admin-vue    Vue providers, tables, forms, page bindings
```

UI shells contain layout, theme, navigation presentation, and a component
registry. They do not duplicate API clients, authorization logic, resource
definitions, i18n business keys, or list/form state.

### 14.2 UI Library Strategy

- Default React shell uses Refine providers for data, auth, access control, and
  routing integration.
- Ant Design Pro and shadcn shells remain visual shells over the shared React
  runtime.
- Vue shells use a Vue-native adapter implementing the same domain contracts.
- No shell depends on another shell.
- Multiple shells remain supported, but they consume shared source packages and
  produce independent build artifacts.

### 14.3 Admin API Contract

The Admin API supports:

- Refine-compatible nested `filters`, `sorters`, `pagination`, and `meta`.
- A single canonical query grammar with no alternative dialect.
- Explicit response envelopes.
- Stable error codes.
- ETags and If-Match optimistic locking.
- Idempotency keys.
- Relation expansion.
- Saved view definitions.

The official Refine REST Provider must pass conformance without a custom
translation layer for basic CRUD, filter, sort, and pagination behavior.

### 14.4 Frontend Consistency Gate

CI verifies:

- Admin schema SHA matches generated TypeScript artifact.
- Every menu component key exists in every enabled shell.
- Every resource route maps to a generated or custom component.
- English and Chinese dictionaries contain the same keys.
- Each shell passes the same UI contract tests.

## 15. Data Runtime

### 15.1 Query Plan

```text
QueryPlan {
  resource_id
  filter: FilterExpr
  sort: SortSpec[]
  projection: Projection
  pagination: OffsetPagination | CursorPagination
  relations: RelationLoad[]
  aggregates: AggregateSpec[]
  scope_obligations: Obligation[]
}
```

`FilterExpr` supports:

```text
eq, ne, gt, gte, lt, lte
in, not_in
is_null, is_not_null
starts_with, ends_with, contains
between
date_range
and, or, not
```

Field types determine value parsing. A string query value is not forwarded to
SQL until it has been parsed against the field schema and validated against the
resource field allow-list.

### 15.2 Unit Of Work

```text
UnitOfWork::transaction(|tx| {
  write_domain_record(tx)
  append_audit(tx)
  append_outbox(tx)
  enqueue_after_commit(tx)
})
```

Rules:

- Business write, audit, idempotency completion, and outbox insertion commit
  atomically when required by the resource.
- A failure to persist mandatory audit data fails the business write.
- Post-commit jobs are published through the outbox.
- External side effects occur only after commit or as an explicitly documented
  compensating operation.

### 15.3 Provider Contract

Resource data providers support:

- List.
- Find.
- Create.
- Update.
- Patch.
- Delete.
- Restore.
- Purge.
- Aggregate.
- Custom action hooks.

Providers receive secured query/command objects, never raw untrusted filters.

Providers that execute mutations expose transaction-aware `create_in`,
`update_in`, `delete_in`, and action hooks. `AdminRuntime` must run generated
CRUD, mandatory audit, idempotency completion, and outbox insertion inside one
transaction when the resource requires transactional guarantees.

### 15.4 Migration Runtime

Migration commands:

```text
forge migrate plan
forge migrate check
forge migrate up
forge migrate down --to <version>
```

Production startup may be configured to verify-only rather than auto-apply.

The migration system records:

- One owner identity: host, core module, or extension.
- Composite migration identity of owner kind, owner ID, and version.
- Host version.
- Checksum.
- Applied timestamp.
- Execution duration.
- Failure details.

Checksum changes to an applied migration fail validation.

The canonical applied ledger is one table keyed by owner kind, owner ID, and
version. Failed and successful attempts are recorded separately from the applied
ledger so a rolled-back migration still leaves an auditable failure result.
Pre-cutover ledger tables are converted by one immutable database migration;
runtime code reads and writes only the canonical ledger and has no alias,
fallback, or dual-write path.

## 16. Authentication And Authorization

### 16.1 Authentication

Supported first-party adapters:

- Username/password.
- HttpOnly session cookie.
- Bearer token for service clients.
- API keys.
- OIDC.
- SAML as an optional enterprise adapter.

Optional features:

- TOTP MFA.
- WebAuthn.
- Invitations.
- Password reset.
- Session listing and revocation.
- Administrative impersonation with mandatory audit.

Passwords use Argon2id or another vetted industry-standard implementation.

### 16.2 Authorization Decision

```text
AuthorizationDecision {
  effect: Allow | Deny
  reason_code: stable string
  safe_message: optional localized text
  row_obligations: RowConstraint[]
  hidden_fields: FieldMask
  obligations: PolicyObligation[]
}
```

Rules:

- Unknown actions deny.
- Missing resource access denies.
- Missing required scope denies or returns no rows.
- Field visibility is applied to reads, writes, filters, sorts, exports, audit,
  and metadata.
- Permission and session caches include `perm_version`.
- User disablement, role changes, entry changes, and password reset invalidate
  affected sessions synchronously or through a durable revocation queue.

### 16.3 Policy Adapters

Forge ships an explicit RBAC/ABAC policy implementation.

Casbin or another expression engine may be used through an optional Policy
Adapter for customers that require dynamic policy expressions. Dynamic policy
must return typed obligations and cannot bypass Forge's field/row enforcement.

## 17. Jobs, Events, And Workflow

### 17.1 Job Contract

Jobs define:

- Name.
- Handler.
- Permission to enqueue.
- Payload schema.
- Idempotency requirement.
- Retry policy.
- Timeout.
- Lease behavior.
- Priority.
- Unique key expression.
- Dead-letter policy.

Queue capabilities:

- Delayed jobs.
- Unique pending jobs.
- Priority ordering.
- Atomic batch enqueue.
- Lease heartbeat.
- Cancellation.
- Dead-letter requeue/discard.
- Metrics and tracing.

### 17.2 Domain Events And Outbox

Domain events are typed, versioned, and published through an outbox.

Event envelope:

```text
EventEnvelope {
  id
  name
  version
  occurred_at
  actor
  trace_context
  payload
}
```

Event consumers must be idempotent.

### 17.3 Workflow Adapter

Forge defines a durable-workflow contract but does not implement an event-sourced
workflow server.

Temporal is the reference external adapter. Workflow code is deterministic and
side effects run in Activities. Forge Jobs remain suitable for short background
work and scheduled tasks.

## 18. Agent Runtime

### 18.1 Core Types

```text
AgentDefinition<Deps, Output> {
  id
  instructions
  model_policy
  tools
  guardrails
  handoffs
  output_schema
  limits
}

AgentRunState {
  format_version
  run_id
  conversation_id
  status
  turn
  input
  messages
  usage
  deadline
  pending_model_call
  pending_tool_calls
  approval_state
  tool_execution_ledger
  guardrail_results
  trace_context
  metadata
}
```

`tool_execution_ledger` contains one record per tool call:

```text
ToolExecutionRecord {
  tool_call_id
  tool_name
  arguments_hash
  status: Prepared | InFlight | Succeeded | Failed | Unknown
  attempt
  result_or_error
  started_at
  finished_at
}
```

Before executing a tool, Forge atomically marks the record `InFlight`. A resume
with `Succeeded` returns the stored result. A resume with `InFlight` after a
process crash becomes `Unknown`; idempotent tools may be retried, while
non-idempotent tools require a documented recovery decision. Forge does not claim
exactly-once external side effects across the crash window.

Run steps:

```text
CallModel
CallTools
AwaitApproval
Done
Failed
Cancelled
```

### 18.2 Implementation Strategy

- Use Rig as the first candidate implementation for the model/tool loop.
- Keep `forge-agent` contracts independent of Rig.
- Expose Rig through `forge-agent-rig`.
- Rebuild Forge's current prototype runner only if Rig cannot meet the stable
  run-state, approval, streaming, and tracing requirements.

### 18.3 Tool Contract

Tools define:

- Stable name.
- Description.
- JSON input/output schema.
- Permission code.
- Idempotency class.
- Timeout.
- Approval requirement.
- Durability placement.
- Trace attributes.

Tool arguments are validated before execution. Tool errors distinguish:

- Invalid arguments.
- Permission denied.
- Approval denied.
- Retryable execution failure.
- Terminal execution failure.
- Cancellation.

### 18.4 Guardrails

Supported guardrails:

- Input.
- Output.
- Tool input.
- Tool output.

Guardrail results are persisted in the run state and emitted as trace spans.

### 18.5 Streaming

The Agent runtime emits structured stream events:

- Run started/finished.
- Model request started/stream delta/finished.
- Tool requested/approved/denied/started/finished.
- Guardrail started/finished/failed.
- Handoff started/finished.

Streaming event schemas are versioned.

### 18.6 Graph Orchestration

LangGraph-style state graphs are optional.

The graph layer may use the same checkpoint and trace contracts, but the base
Agent runtime must work without a graph.

## 19. Observability And Audit

### 19.1 Trace Context

Forge propagates W3C `traceparent` through:

- HTTP.
- Queue envelopes.
- Scheduled jobs.
- Workflow adapters.
- Agent runs.
- External HTTP calls.

### 19.2 Span Schema

Required span families:

- HTTP server/client.
- Database.
- Auth.
- Admin action.
- Job.
- Workflow.
- Agent run.
- Model call.
- Tool call.
- Guardrail.
- Approval.

Span attributes follow OTel naming where available. Forge-specific attributes
use a documented `forge.*` namespace.

### 19.3 Redaction

Redaction applies before export to:

- Passwords and tokens.
- Cookies and API keys.
- Declared secret fields.
- Prompt/message content when configured.
- Tool arguments/results marked sensitive.
- Provider errors that may echo credentials.

### 19.4 Audit

Audit is distinct from observability. Audit records are durable, queryable,
authorized, projected, and retained according to policy. Mandatory audit writes
join the business transaction for resources declaring `RequireAudit`; optional
audit may be asynchronous only when the resource explicitly opts out.

## 20. Storage And Media

The storage contract supports:

- Local filesystem for development.
- S3-compatible object storage for production.
- Explicit content-type and extension validation.
- Size limits.
- Virus-scanning adapter boundary.
- Signed upload/download URLs.
- Tenant and actor scope.
- Metadata storage independent of bytes.
- Resumable uploads as a future adapter capability.

Signed URLs are bearer capabilities. Authorization is checked when the URL is
issued. Sensitive downloads that require revocation or per-request scope checks
must use a Forge download proxy; direct object-store URLs are documented as
short-lived capabilities with no post-issuance scope recheck.

## 21. Configuration And Secrets

Configuration sources:

1. Built-in defaults.
2. TOML files.
3. Environment variables.
4. Secret provider adapter.
5. CLI overrides for development.

Rules:

- Every field has a type and validation rule.
- Production startup fails on unknown critical configuration.
- Secrets are opaque `SecretString` values and never implement `Debug` or
  `Serialize`.
- Extension configuration is validated against its manifest schema.
- Configuration changes requiring restart are explicit.

## 22. HTTP And API

### 22.1 Web Contract

The Web contract defines:

- Router.
- Request/response types.
- Extractors.
- Middleware.
- Handler.
- Error envelope.
- Validation.
- Rate limiting.
- Request IDs.
- Idempotency.

Axum remains the reference adapter.

### 22.2 Route Metadata

Routes declare:

- Method and normalized path.
- Operation ID.
- Summary/description.
- Tags.
- Required permissions.
- Request and response schemas.
- Error responses.
- Whether authentication is required.
- Whether idempotency is supported.

OpenAPI is generated from route metadata and validated against registered
routes.

### 22.3 Error Model

```text
ErrorEnvelope {
  code: stable string
  message: safe string
  request_id: string
  details?: structured details
}
```

Internal errors and stack traces remain in tracing.

## 23. Developer Tooling

### 23.1 CLI

Required commands:

```text
forge new app
forge new extension
forge check
forge dev
forge schema export
forge extension test
forge migrate plan
forge migrate check
forge doctor
```

`forge check` runs the same system checks used by production startup.

### 23.2 Testkit And Conformance

`forge-testkit` provides:

- In-memory Container and ModuleApp builders.
- Test principals and policies.
- Memory data providers.
- Fake clocks.
- Fake model gateway.
- Test traces.
- Temporary databases.
- Extension harnesses.

`forge-conformance` provides suites for:

- Web adapters.
- Data providers.
- Session stores.
- Cache stores.
- Queue implementations.
- Checkpointers.
- Model gateways.
- Admin schema renderers.
- UI provider implementations.

## 24. Testing Strategy

### 24.1 Unit Tests

Test contract logic, parsers, policy decisions, filters, state transitions, and
error mapping.

### 24.2 Contract Tests

Every adapter runs the same conformance suite. A backend cannot claim support
unless it passes the relevant suite.

### 24.3 Integration Tests

- PostgreSQL migrations and transactions.
- Redis sessions and locks.
- OIDC callback flows.
- Job leases and unique enqueue.
- Outbox publication.
- Agent resume and approvals.
- OTLP trace propagation.

### 24.4 End-To-End Tests

- Fresh install.
- Login, CRUD, export/import, audit, and access control.
- API and Worker as separate processes.
- Extension install and validation failure.
- Generated Admin schema matching each shell.
- Agent pause, approve, resume, and trace.

### 24.5 Security And Reliability Tests

- Field/mass-assignment denial.
- Row scope bypass attempts.
- Route and menu conflicts.
- Session invalidation.
- Rate limiting and body limits.
- Migration checksum mismatch.
- Queue lease loss.
- Agent duplicate tool execution prevention.
- Graceful shutdown under in-flight work.

## 25. Release And Compatibility

- Forge follows semantic versioning for public crates.
- Extension API versions are independent from product versions.
- Schema artifacts are versioned and checksummed.
- Deprecations include a replacement and at least one minor release window.
- Stable migrations never change after release.
- Extension compatibility is checked before startup.
- A supported-version matrix is published for Rust, PostgreSQL, Redis, Node,
  and browser targets.
- Security releases can backport fixes without changing public contracts.

## 26. Migration Strategy

This strategy changes production code through coordinated, atomic cuts. It does
not add transitional runtime compatibility layers. Persisted data may require an
immutable one-time migration, and external protocols may retain their explicitly
versioned compatibility guarantees.

### Phase 0: Baseline And Safety Nets

- Add contract-focused tests around current security behavior.
- Establish schema and generated artifact snapshots.
- Add a repository-wide dependency and architecture check.
- Record performance and startup baselines.

### Phase 1: Contracts And Extension Manifest

- Introduce `forge-contracts`.
- Introduce `ExtensionManifest` and typed capability contributions.
- Add system checks before side effects.
- Add `forge-testkit`.
- Convert core capabilities to ordinary `Module` implementations first.

### Phase 2: Process Roles And Runtime Composition

- Add process-role selection.
- Separate API, Worker, and Scheduler startup.
- Add role-specific readiness and shutdown.
- Keep `all` mode for development.

### Phase 3: Admin Specification

- Introduce `AdminResourceSpec` as the sole Admin resource model.
- Add fields, views, filters, relations, and actions.
- Export generated JSON and TypeScript artifacts.
- Add metadata endpoint.
- Convert system, task, and storage capabilities; convert orders and CRM to
  application business extensions.

### Phase 4: Frontend Consolidation

- Create `packages/admin-spec`, `admin-core`, `admin-react`, and `admin-vue`.
- Move API client, auth, permissions, menu, resources, list/form state, and i18n
  keys to shared packages.
- Reduce each shell to theme, layout, visual components, and registry.
- Add schema and registry consistency gates.

### Phase 5: Data And Admin Upgrade

- Introduce typed QueryPlan and filter AST.
- Add cursor pagination, relations, aggregates, and saved views.
- Add UnitOfWork, transactional audit, idempotency, and outbox.
- Implement standard Refine provider compatibility.

### Phase 6: Jobs, Workflow, And Events

- Add unique jobs, priority, delay, and atomic batch enqueue.
- Add typed domain events and outbox publisher.
- Add Temporal adapter and workflow conformance tests.

### Phase 7: Agent Foundation

- Prove Rig against Forge Agent requirements.
- Implement `forge-agent-rig`.
- Replace prototype RunState with versioned persisted state.
- Add approvals, guardrails, streaming, memory, and trace adapters.
- Add Agent conformance tests.

### Phase 8: Ecosystem And Release

- Add remote extension protocol only when the Host enables extension support.
- Add full CLI and extension packaging.
- Add supported-version matrix and upgrade tooling.
- Publish platform templates and examples.
- Cut a stable Forge 1.0 release.

## 27. Acceptance Criteria

The platform foundation is complete when all of the following are true:

1. A minimal application can compile and run without Admin, Agent, or Jobs.
2. A headless worker can run without HTTP.
3. API and Worker can run as separate processes.
4. An extension outside the Forge repository can compile against a stable extension
   API and pass the extension conformance suite.
5. Duplicate modules, extensions, routes, resources, menus, permissions, jobs,
   and migration versions fail before side effects.
6. Every menu component key is validated against every enabled UI shell.
7. Admin schema generation produces identical types and validators for React
   and Vue from one source.
8. The official Refine REST Provider passes CRUD, filter, sort, and pagination
   conformance.
9. Resource relations avoid N+1 queries in generated list views.
10. Custom actions support permission, input schema, confirmation, audit, and
    idempotency.
11. Field visibility and row scope apply consistently to read, write, filter,
    sort, export, metadata, and audit.
12. User disablement and permission changes invalidate active sessions.
13. Business write, mandatory audit, idempotency completion, and outbox can
    commit atomically.
14. Jobs support unique keys, priority, delay, leases, retries, and dead letters.
15. Temporal workflow adapter passes workflow/activity conformance.
16. Agent run state persists across processes and resumes without caller-provided
    completed history.
17. Tool approvals and execution claims survive serialization; checkpointed
    successful results are never executed twice, and unknown in-flight calls
    follow an explicit recovery policy.
18. Agent, Model, Tool, Guardrail, Job, HTTP, and Data spans share trace context.
19. OpenAPI contains every public route and schema generated from route metadata.
20. `forge check` reports the same errors that would stop production startup.
21. At least one external extension and one customer-style application use only
    public contracts.
22. CI runs Rust, frontend, contract, conformance, migration, security, and
    end-to-end gates.
23. Core capability crates do not depend on extension infrastructure; extension
    crates use public contracts/APIs rather than another feature runtime's
    internal implementation.
24. Production crates and frontend packages have one authoritative
    implementation of each contract; there are no transitional aliases,
    compatibility shims, fallback reads, dual writes, or parallel registries.

## 28. Risks And Mitigations

| Risk | Mitigation |
|---|---|
| Contract work delays product delivery | Use isolated implementation branches and atomic cutover commits; merge only code paths in which one contract is authoritative |
| Frontend consolidation accidentally creates a shared runtime lockstep | Share source packages but version artifacts and allow each shell to build independently |
| Rig does not fit Forge requirements | Validate with a time-boxed adapter spike before replacing the current prototype |
| Extension API becomes too broad | Capability-gated contributions and stable schema revisions; no arbitrary host internals |
| Remote extensions introduce security risk | Scoped tokens, no database access, signed packages, deny-by-default permissions |
| Query AST becomes a mini ORM | Limit to query/command contracts and adapter execution; no entity lifecycle manager |
| Transactional audit reduces throughput | Batch within transaction only where policy requires; asynchronous audit remains configurable for low-risk resources |
| Agent state becomes provider-specific | Persist Forge run state, not raw provider objects; provider responses are metadata |
| Observability leaks secrets | Central redaction, content export disabled by default for prompts/tools |
| Generated UI reduces flexibility | Custom pages remain first-class; generation covers standard CRUD only |

## 29. Decisions Left To Implementation

Implementers may choose:

- Exact crate splitting within the proposed architecture when no dependency
  violation is introduced.
- Whether a shared package is published independently or embedded into release
  artifacts.
- The first remote-extension transport after gRPC and HTTP spike results.
- Whether VeeValidate, React Hook Form, TanStack Form, or framework-native form
  state is the best per-shell implementation.
- The exact cursor encoding scheme.
- Concrete OTel attribute names not covered by the GenAI conventions.

Implementers may not weaken:

- Default-deny authorization.
- Fail-closed field and scope handling.
- Pre-side-effect validation.
- Versioned persistent formats.
- Shared Admin specification.
- Process role separation.
- Transactional audit/outbox guarantees for resources that require them.
- Self-contained Agent resume semantics.

## 30. Source Evidence

This design is informed by direct source review of the vendored references:

- Loco: process roles, boot pipeline, unique queue jobs.
- FastAPI: dependency graph and OpenAPI generation from one model.
- Laravel: provider phases, policy responses, application composition.
- Django: admin registration, policy objects, permissions, system checks.
- FastAPIAdmin: extension discovery and route conflict checks; data-scope and
  session invalidation are explicit anti-patterns.
- Filament: declarative resources, forms, tables, actions, relations.
- Refine: headless provider contracts and UI interchangeability.
- LangGraph: durable state, checkpoint history, pending writes, interrupts.
- Pydantic AI: typed run context, tool schemas, approvals, usage and deadlines.
- OpenAI Agents: runner loop, guardrails, handoffs, versioned run state.
- Rig: Rust sans-I/O AgentRun, serialized approval/resume.
- Temporal: workflow/activity separation and external durable execution.
- Langfuse: trace ingestion, normalized tool/message IO, flush/shutdown rigor.
- Casbin: optional dynamic policy and explainable enforcement.
- SQLAdmin, AdminJS, ActiveAdmin: visibility/access separation and action hooks.
- gin-vue-admin, go-admin: administrative feature checklist; not architectural
  defaults.

## 31. Builder Review Notes

This document is intentionally broader than a single implementation plan. It
defines the foundation contract that the implementation plan must decompose.

The plan should produce independently testable milestones:

- Contracts and system checks.
- Process roles.
- Admin specification and shared frontend packages.
- Data/query/transaction upgrades.
- Jobs/events/workflow.
- Agent runtime.
- Tooling and release readiness.

Each milestone must leave the reference product buildable and testable.



