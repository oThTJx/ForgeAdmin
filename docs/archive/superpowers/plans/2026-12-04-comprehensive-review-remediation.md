> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Release Readiness and Contract Fidelity Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` in this session. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make a clean clone boot (`docker compose up --build` → `/ready` 200), make profile/catalog/Admin contract single-sourced, and stop shipping doc claims the code does not back.

**Architecture:** Resolve profiles from embedded TOML with explicit CLI/env overrides; register Modules in `forge-kernel` at link time and build them through a typed `ModuleBuildContext`; assemble every Profile from `resolved.modules`; validate DI dependencies before the listener binds; derive the Admin resource table from `admin-schema.json` plus the frontend i18n dictionary; align docs/gates with reality.

**Tech Stack:** Rust 1.85+, Tokio, Axum adapter, Postgres/sqlx, `inventory`, serde_json, React 18, TypeScript, Ant Design Pro, Vitest, PowerShell/bash CI twins.

**Spec:** `docs/superpowers/specs/2026-12-04-comprehensive-review-remediation.md`

**Follow-on:** `docs/superpowers/plans/2026-12-04-module-ecosystem-plan.md` (0.2) starts after this plan's Tasks 1–3 and 6 pass their checkpoints **and** Plan 1 Tasks 3–6 pass. Plan 3B Tasks 6–7 (0.2 MCP) may start after this plan's Final Checkpoint.

**Status:** v3 (2026-12-04 review revision). v2's status table was re-checked against `15ae21d` + working tree; three v1 items were stale, and the registry/host/UI designs were under-specified. This revision removes those claims and fixes the designs.

| v1 item | Re-verified actual (2026-12-04) | Covered by (v3) | Evidence |
|---|---|---|---|
| 1 CRLF invariance | Done | — | `pnpm --filter forge-admin-web test` (schema suite); `.gitattributes` tracked |
| 2 Remove Extension worldview | Done | — | `git ls-files proto` empty; standards gate rejects the path |
| 3 Dashboard aggregates | Done | — | aggregate endpoint + charts |
| 4 Typed filters + saved views | Filters done; saved views are per-user localStorage; sharing is **out of scope for 0.x** (not deferred to an unowned task) | Task 6 | `resources.ts` filters; no saved-view share endpoint |
| 5 Non-Admin Modules | **Partial** | **Task 3** | `api-minimal` takes then discards `/health`; host hard-codes modules; no profile assembly |
| 6 Accessibility + product docs | Login copy already i18n; dark/light muted contrast is **12.90:1 / 5.89:1**, not 2.5:1; remaining gap is icon-only `aria-label` | **Task 11** + Task 7 | `login.tsx` uses `auth.*`; `styles.css` tokens; `HeaderActions.tsx` |
| 7 Cleanup | Nothing present; `git ls-files packages templates proto examples/golden-path-ui/dist` is empty | **Task 7** (gate honesty only) | `git ls-files` |

**No Plan 0 task has started.** "In progress" in previous program notes meant "authorized"; progress is the checkboxes below.

## Global Constraints

- Rust MSRV 1.85; no new HTTP framework, no second ORM, no second Admin SPA.
- A released binary must resolve profiles without the repository tree. Precedence is: `--profile` (CLI) > `FORGE_PROFILE_DIR` > embedded admin profile. Bundle source is `--bundles-dir` > `FORGE_BUNDLES_DIR` > embedded bundles.
- Module id is `forge.module.*`; the link-time registry is the only descriptor source.
- Unknown module or missing Cargo feature fails at startup, never silently skips.
- `AdminResourceSpec` is Stable v1: additive changes only; checksum drift still fails CI.
- Every behavior change starts with a failing test (RED before GREEN).
- Every task leaves `scripts/ci.sh` runnable; a task may not delete a package that CI still references.
- No public host-assembly free functions may be added back to Modules.
- Docs may not claim a gate that does not run in `scripts/ci.sh`.
- Single-contract exception: `AdminResourceSpec` CRUD remains a compatibility projection in 0.1.x; the Capability catalog is the only **new** invokable contract. MCP meta tools project the Admin compatibility surface until Plan 1 + Plan 4A land.

## Review Focus

- A binary copied to `/usr/local/bin` with no repo still boots.
- A profile row whose Module was not compiled fails at boot with the module id in the error.
- A missing Shared binding fails `host::build` before the TCP listener binds.
- A field added in Rust appears in the Admin list with its i18n label, without editing `resources.ts`.
- A CJK search term survives percent-decoding through the HTTP adapter.
- `api-minimal` exposes `/health` and no `/admin/*` route; `--role worker` binds no listener.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Link-time registration misses a Module under some link modes | High | `--list-modules` + `scripts/check-registry-matrix.ps1` asserts the compiled id set per feature set |
| Embedded profile makes config changes require a rebuild | Med | `--profile` / `FORGE_PROFILE_DIR` override first; embedded is default only |
| Single-host consolidation breaks existing gates | High | Task 3 updates `ci.sh`, `check-standards`, `check-dep-edges`, `security-audit`, and both smoke scripts in the same commit |
| Schema-derived UI degrades labels/editors | Med | `labelKey` convention + i18n coverage test; per-resource overrides only for cells/routes |
| Boot-time DI validation rejects optional services | Med | Only `required` bindings are validated; optional ones tagged |
| Touching migrations during release work | High | No migration text edits in this plan; schema changes go through new versions |

## Open Questions

- crates.io publication for `forge-kernel` / `forge-contracts` — blocks only 1.0, not this plan.
- Saved-view sharing — out of scope for 0.x; no task owns it.
- `v0.1.0` tag — create **only** at Final Checkpoint (after Tasks 1–11).

---

### Task 1: Embedded Profile Resolution (P0)

**Files:**
- Create: `crates/compose/forge-compose/src/embedded.rs`
- Modify: `crates/compose/forge-compose/src/lib.rs`
- Modify: `crates/compose/forge-compose/src/patch.rs` (add `resolve_from_parts`)
- Modify: `crates/compose/forge-compose/src/types.rs` (`HostKind`, `ProfileManifest.kind`)
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/main.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Test: `crates/compose/forge-compose/tests/embedded.rs`, `apps/forge-admin/server/tests/profile_boot.rs`

**Interfaces:**
- `EmbeddedProfile { profile_toml: &'static str, bundles: &'static [(&'static str, &'static str)] }`
- `resolve_embedded(embedded: EmbeddedProfile) -> Result<ResolvedProfile, ComposeError>`
- `resolve_from_parts(profile: ProfileManifest, bundles: &[BundleManifest]) -> Result<ResolvedProfile, ComposeError>` — the shared merge/patch path, no filesystem access.
- `HostKind { Admin, Minimal }` (serde default `Admin`); `ProfileManifest.kind` and
  `ResolvedProfile.kind`. `apps/forge-admin/profile.toml` declares `kind = "admin"`;
  `apps/api-minimal/profile.toml` and `apps/worker/profile.toml` declare
  `kind = "minimal"`.
- `BundleSource { Embedded, Dir(PathBuf) }`
- `ProfileSource { Embedded, Dir(PathBuf), File { profile: PathBuf, bundles: BundleSource } }`
- `load_resolved(source: ProfileSource) -> Result<ResolvedProfile, String>`; `config.rs` selects the source with the precedence in Global Constraints.
- `--check-profile` prints `dump_profile` and exits 0. `--list-modules` prints sorted compiled ids and exits 0 (used by Task 2).

- [x] **Step 1: Write the failing embedded-resolution test**

```rust
let resolved = resolve_embedded(EmbeddedProfile {
    profile_toml: "name = \"t\"\nbundles = [\"base\"]\n",
    bundles: &[("base", "name = \"base\"\n[[modules]]\nid = \"system\"\nmodule = \"forge.module.system\"\nenable = true\n")],
}).unwrap();
assert_eq!(resolved.modules[0].module, "forge.module.system");
```

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-compose --test embedded`
Expected: FAIL — `resolve_embedded` not found.

- [x] **Step 3: Implement `resolve_from_parts` and `resolve_embedded`**

Parse the profile string, index bundles by `name`, and reuse the existing patch/merge path; no filesystem access in either function.

- [x] **Step 4: Replace `repo_root()` in the host**

`include_str!` the admin profile and the four bundle files (base, admin, api-minimal, worker). Default to embedded; `FORGE_PROFILE_DIR` reads `<dir>/profile.toml` + `<dir>/bundles/*.bundle.toml`; `--profile` reads one file and uses embedded bundles unless `--bundles-dir` / `FORGE_BUNDLES_DIR` is set. Delete `fn repo_root()`.

- [x] **Step 5: Add `--check-profile` and verify**

`main.rs` parses CLI flags before `AppConfig::from_env` and handles `--check-profile` by loading the resolved profile, printing `dump_profile`, and exiting 0. Test runs the built binary from `std::env::temp_dir()` and asserts exit 0.

Run: `cargo test -p forge-admin-server --test profile_boot`
Expected: PASS.

- [x] **Step 6: Add the container smoke**

Create `scripts/check-admin-image.sh`: build `deploy/Dockerfile.api`, then run `docker run --rm <image> --check-profile` and assert exit 0. Wire it into `scripts/ci.sh` behind a `docker` availability check.

- [x] **Step 7: Commit**

```bash
git add crates/compose/forge-compose apps/forge-admin/server scripts
git commit -m "fix: resolve profiles without the source tree"
```

### Task 2: Link-Time Module Registry (P0)

**Files:**
- Modify: `crates/kernel/forge-kernel/Cargo.toml` (add `inventory`)
- Create: `crates/kernel/forge-kernel/src/module/factory.rs`
- Modify: `crates/kernel/forge-kernel/src/module/mod.rs` (exports + macro re-export)
- Create: `crates/runtime/forge-data/src/service.rs` (`SharedExecutor`)
- Modify: `crates/runtime/forge-data/src/lib.rs`
- Modify: `crates/modules/forge-module-{system,task,storage,orders,crm,health,worker}/src/lib.rs` (7 modules)
- Modify: `apps/forge-admin/server/src/catalog.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/main.rs` (`--list-modules`)
- Create: `scripts/check-registry-matrix.ps1` (+ `.sh` twin)
- Test: `crates/kernel/forge-kernel/tests/module_factory.rs`, `apps/forge-admin/server/tests/catalog.rs`

**Interfaces:**

```rust
pub struct ServiceBag { /* TypeId -> Arc<dyn Any + Send + Sync> */ }
impl ServiceBag {
    pub fn new() -> Self;
    pub fn insert<T: Send + Sync + 'static>(&mut self, value: Arc<T>);
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>>;
}

#[derive(Clone)]
pub struct ModuleBuildContext { /* Arc<ServiceBag> */ }
impl ModuleBuildContext {
    pub fn new(services: Arc<ServiceBag>) -> Self;
    pub fn require<T: Send + Sync + 'static>(&self) -> ModuleResult<Arc<T>>;
}

pub struct ModuleRegistrationEntry {
    pub id: &'static str,
    pub descriptor: fn() -> ModuleDescriptor,
    pub build: fn(&ModuleBuildContext) -> ModuleResult<Arc<dyn Module>>,
}
inventory::collect!(ModuleRegistrationEntry);

pub fn compiled(id: &str) -> Option<&'static ModuleRegistrationEntry>;
pub fn compiled_ids() -> Vec<&'static str>;

// Re-export inventory from the kernel so Module crates do not add a dependency.
#[macro_export]
macro_rules! forge_module_registration {
    ($id:expr, $descriptor:expr, $build:expr) => { /* inventory::submit! */ };
}
```

- `forge_data::SharedExecutor(pub Arc<dyn Executor>)` is the typed handle modules use; `forge-compose` and `forge-kernel` never depend on `forge-data`.
- Every module submits exactly one entry. Stateless modules use
  `forge_module_registration!(MODULE_ID, || Type.descriptor(), |_| Ok(Arc::new(Type)))`;
  orders/crm use `ctx.require::<SharedExecutor>()` and
  `OrdersModule::new(handle.0.clone())`. Non-capturing closures coerce to the
  `fn` pointer fields.
- `descriptor` must be the same function `Module::descriptor` uses (a closure
  calling it, or the existing `catalog_descriptor` that `Module::descriptor`
  delegates to). No second descriptor body.

- [x] **Step 1: Write the failing factory test**

Register a test module with a factory that requires a test service; assert `compiled(id)` returns the entry, `(entry.descriptor)()` works, and a missing service returns a typed error naming the service.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-kernel --test module_factory`
Expected: FAIL.

- [x] **Step 3: Implement `ServiceBag`, factory, registry, and the macro**

Add `inventory::collect!`; keep the registry `Sync` (fn pointers only); no runtime reflection and no `ModuleRegistration` name (that name already belongs to `forge_kernel::module::ModuleRegistration`).

- [x] **Step 4: Submit from every Module and delete the hand-written catalog**

Each module adds one `forge_module_registration!(MODULE_ID, descriptor_expr, build_expr);`.
`catalog::describe` delegates to `compiled(id).map(|r| (r.descriptor)())`;
`require_feature` iterates every enabled `resolved.modules` row and errors with
`module not compiled: <id>`. Remove `let _ = resolved;`.

- [x] **Step 5: Add `--list-modules` and the feature matrix**

`--list-modules` prints one id per line, sorted. `scripts/check-registry-matrix.ps1` runs the binary with `--no-default-features`, `--no-default-features --features profile-health`, `--no-default-features --features profile-worker`, `--no-default-features --features orders`, and `--all-features`, comparing each output with the expected set; wire it into `scripts/ci.sh`.

- [x] **Step 6: Verify feature fail-closed**

Run: `cargo test -p forge-admin-server --test catalog`
Expected: PASS; a profile row absent from the binary produces `module not compiled: <id>`.

- [x] **Step 7: Commit**

```bash
git add crates/kernel crates/runtime/forge-data crates/modules apps/forge-admin/server scripts
git commit -m "refactor: register modules at link time, drop hand-written catalog"
```

### Task 3: One Host Binary with Profiles (P0)

**Files:**
- Delete: `apps/api-minimal/Cargo.toml`, `apps/api-minimal/src/main.rs`
- Delete: `apps/worker/Cargo.toml`, `apps/worker/src/main.rs`
- Keep (profiles only): `apps/api-minimal/profile.toml`, `apps/worker/profile.toml`
- Modify: `apps/forge-admin/profile.toml` (explicit `kind = "admin"`),
  `apps/api-minimal/profile.toml` / `apps/worker/profile.toml` (`kind = "minimal"`)
- Modify: root `Cargo.toml` members
- Modify: `apps/forge-admin/server/Cargo.toml` (optional `profile-health` / `profile-worker`, default on)
- Modify: `apps/forge-admin/server/src/main.rs`, `src/app.rs`, `src/config.rs`, `src/host.rs`, `src/runtime.rs`, `src/wiring/modules.rs`, `src/wiring/di.rs`
- Modify: `scripts/ci.sh`, `scripts/smoke-examples.ps1`, `scripts/smoke-examples.sh`, `scripts/check-dep-edges.ps1`, `scripts/check-dep-edges.sh`, `scripts/check-standards.ps1`, `scripts/check-standards.sh`, `scripts/security-audit.ps1`, `scripts/security-audit.sh`
- Test: `apps/forge-admin/server/tests/profile_hosts.rs`, `apps/forge-admin/server/tests/worker_role.rs`

**Interfaces:**
- CLI: `--profile <path>`, `--bundles-dir <path>`, `--role <api|worker|scheduler|all>`, `--check-profile`, `--list-modules`.
- `AppConfig.database_url: Option<String>`; admin/worker roles require it, api-minimal does not.
- `fn build_modules(resolved: &ResolvedProfile, ctx: &ModuleBuildContext) -> Result<ModuleAssembly, String>` — iterates enabled rows through `compiled`, uses `ModuleAppBuilder::module_arc`, no hard-coded module sets.
- `pub struct AdminHostInput { pub config: AppConfig, pub resolved: ResolvedProfile, pub modules: ModuleAssembly }`
- `fn build_admin_host(input: AdminHostInput) -> Result<BuiltHost, String>` — the existing Admin wiring (auth, sessions, admin runtime, seeds, HTTP) after module assembly.
- `fn run_minimal_host(resolved, role) -> Result<(), String>` — finish the registration, serve `RouterContribution` for `api`, run `JobWorker::run_forever` for `worker`, run the scheduler loop for `scheduler`; no Admin services and no HTTP for worker/scheduler.
- Profile selection is explicit: `resolved.kind == HostKind::Admin` uses
  `build_admin_host`; `HostKind::Minimal` uses `run_minimal_host`. Do not infer
  the host from whether contributions happen to exist.

- [x] **Step 1: Write the failing profile-host test**

Spawn the binary with `--profile apps/api-minimal/profile.toml --role api` on an
ephemeral port with `FORGE_DATABASE_URL` removed from the child environment;
assert `GET /health` 200 and `GET /admin/users` 404. Spawn with
`--profile apps/worker/profile.toml --role worker` and a test
`FORGE_DATABASE_URL`; assert no listener is bound and the resolved module set is
`[forge.module.worker]`. When no test database is configured, assert instead
that the worker build fails before binding with a clear missing-database error.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test profile_hosts --test worker_role`
Expected: FAIL — the flags and unified assembly do not exist.

- [x] **Step 3: Implement profile and role selection**

Resolve profile → `require_feature` → `ServiceBag` (insert `SharedExecutor` only when `FORGE_DATABASE_URL` is set) → `build_modules` → branch on `resolved.kind`. Admin behavior is byte-for-byte the current host path. Minimal profiles skip auth, sessions, admin runtime, seeds, and the Admin router.

- [x] **Step 4: Delete the duplicate hosts and update every gate**

Remove both crates from the workspace and delete their `Cargo.toml` files (a crate with only `profile.toml` has no target and breaks `cargo metadata`). Update:
- `scripts/ci.sh`: replace `cargo check -p forge-api-minimal -p forge-worker` with `cargo check -p forge-admin-server` and the profile checks below.
- `scripts/check-standards.*`: keep `apps/*/profile.toml` as required paths; remove the `Cargo.toml` "members/deps must mention apps/api-minimal|apps/worker" needles.
- `scripts/check-dep-edges.*`: remove `forge-api-minimal` / `forge-worker` package rules and app names.
- `scripts/security-audit.*`: replace `cargo tree -p forge-api-minimal` with `forge-admin --profile apps/api-minimal/profile.toml --check-profile` plus an HTTP smoke asserting `/health` 200 and `/admin/*` 404.
- `scripts/smoke-examples.*`: use the single binary and profiles, not deleted packages.

- [x] **Step 5: Verify**

```text
cargo run -p forge-admin-server -- --profile apps/worker/profile.toml --role worker --check-profile
cargo run -p forge-admin-server -- --profile apps/api-minimal/profile.toml --role api --check-profile
cargo test -p forge-admin-server -p forge-compose
```

Expected: PASS; one host, three profiles, no duplicate host crates.

- [x] **Step 6: Commit**

```bash
git add apps Cargo.toml scripts
git commit -m "refactor: one host binary with profile and role selection"
```

### Checkpoint: after Tasks 1–3

- [x] `cargo test -p forge-compose -p forge-admin-server` passes
- [x] Binary copied outside the repo boots with `--check-profile`
- [x] No duplicate host crates remain; profiles cover admin, api-minimal, worker
- [x] `scripts/ci.sh` still references only existing packages
- [x] Human review before contract/UI work

### Task 4: Declare Host DI Dependencies (P1)

**Files:**
- Modify: `apps/forge-admin/server/src/wiring/di.rs`
- Test: `apps/forge-admin/server/tests/di_missing_binding.rs`

**Interfaces:**
- Consumes: `ContainerBuilder::depend::<Consumer, Dependency>()` (already in kernel; `DiError::MissingDependency` exists).
- Produces: every shared binding declares its consumers' dependencies so `ContainerBuilder::build()` validates a real graph.

- [x] **Step 1: Write the failing missing-binding test**

Build a `ContainerBuilder` with `AdminRuntime` registered and its `Executor` dependency removed; assert `build()` returns `DiError::MissingDependency` (not a request-time 500).

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test di_missing_binding`
Expected: FAIL — `build()` succeeds without the dependency edge.

- [x] **Step 3: Declare dependencies at each bind site**

Add `depend::<A, B>()` after the corresponding `bind*` calls (AdminRuntime→Executor, catalog→database, sessions→directory, jobs→outbox, etc.). Keep optional services out of the required set.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-admin-server`
Expected: PASS; removing any required binding fails at `host::build`.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server
git commit -m "fix: validate host DI graph at build time"
```

### Task 5: Error Taxonomy and CJK Query Decoding (P1)

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/error.rs`
- Modify: `crates/runtime/forge-web/src/error.rs` (the `WebError` definition)
- Modify: `crates/runtime/forge-web/src/extract.rs`
- Modify: `crates/adapters/forge-web-axum/src/lib.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/error_mapping.rs`, `crates/runtime/forge-web/tests/query_decode.rs`, `apps/forge-admin/server/tests/query_cjk.rs`

**Interfaces:**
- `fn from_sqlx(e: &sqlx::Error) -> AdminError` mapping SQLSTATE `23505 → Conflict(409)`, `23503 → BadRequest(400)`, connect/timeout → `Unavailable(503)`.
- `AdminError::Unavailable(String) → WebError::Unavailable(String)` — HTTP 503, machine code `unavailable`.
- `percent_decode(&str) -> String` decodes bytes first, then `String::from_utf8_lossy`.
- The axum outer error path returns `WebResponse::from_error(...)` (JSON envelope), never `(500, String)` text/plain.

- [x] **Step 1: Write failing mapping and decode tests**

```rust
assert_eq!(status_for(sqlstate("23505")), 409);
assert_eq!(status_for(sqlstate("23503")), 400);
assert_eq!(status_for(sqlstate("08006")), 503);
assert_eq!(percent_decode("%E8%AE%A2%E5%8D%95"), "订单");
```

Add an adapter-level test: a handler that echoes `Query<Search { q: String }>` returns `订单` for `?q=%E8%AE%A2%E5%8D%95`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-admin-runtime --test error_mapping && cargo test -p forge-web --test query_decode && cargo test -p forge-admin-server --test query_cjk`
Expected: FAIL (500 / mojibake).

- [x] **Step 3: Implement the mapping and byte-accurate decoding**

Add `WebError::Unavailable` (status 503, code `unavailable`, message preserved). Replace `AdminError::Message(e.to_string())` at SQL call sites with `from_sqlx`; fix `extract.rs`; convert the axum outer error to the JSON envelope.

- [x] **Step 4: Verify**

Run the three focused suites plus `cargo test -p forge-web-axum`.
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime crates/runtime/forge-web crates/adapters/forge-web-axum apps/forge-admin/server
git commit -m "fix: classify SQL errors and decode UTF-8 queries"
```

### Task 6: Schema-Driven Admin Resources (P0)

**Files:**
- Create: `apps/forge-admin/web/src/admin/resources/derive.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/resources.ts` (overrides only)
- Modify: `apps/forge-admin/web/src/admin/index.ts`, `src/App.tsx`, `src/pages/crud-page.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`, `en-US.ts` (missing keys only)
- Delete: `apps/forge-admin/web/src/admin/react/**` and `apps/forge-admin/web/tests/admin/react/**`
- Modify: `apps/forge-admin/web/tests/admin/resources.test.ts`
- Test: `apps/forge-admin/web/tests/admin/resources-derive.test.ts`, `apps/forge-admin/web/tests/admin/i18n-coverage.test.ts`

**Interfaces:**
- Consumes: `AdminSchemaArtifact` (`schema_version`, `resources: AdminResourceSpec[]`). Each `FieldSpec` has `kind`, `list` / `form` / `detail` (`hidden | read_only | read_write`), `filterable`, `filter_operators`, `read_permission`, `write_permission`, `labels` (currently null), `editor` (currently null).
- Produces: `deriveResources(spec: AdminSchemaArtifact, overrides?: ResourceOverrides): ResourceMeta[]`.
- `CellRenderer = (value: unknown, record: Record<string, unknown>) => React.ReactNode`.
- `ResourceOverrides = { cells?: Record<string, CellRenderer>; routes?: Record<string, string>; untranslated?: string[] }`;
  the override is keyed by `resource.id` / `field.key` and wins over derivation.
- Label authority is the frontend i18n dictionary, not the schema: `titleKey = ${resource.id}.title`, `labelKey = ${resource.id}.${field.key}`. Do not emit English labels from field keys. `resources.ts` keeps only per-resource overrides (custom cells/routes), not labels/editors.
- Editor mapping: `text → text`, `int → number`, `bool → switch`, `json → textarea`, `timestamp → datetime`, non-empty `validation.enum_values → select`; an explicit `FieldSpec.editor` wins over the kind mapping; an override wins over both.
- Visibility: `list !== hidden` → column; `form !== hidden` → editor; `detail` drives the detail view.

- [x] **Step 1: Write the failing derivation test**

Use a real-shaped fixture: three fields with `kind: "text"` (`list: "read_write"`), `kind: "text"` (`list: "hidden"`), and `kind: "bool"`; assert 2 columns, editors `text` / `switch`, and `labelKey === "orders.status"`. Add an override fixture and assert the override wins.

- [x] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web exec vitest run tests/admin/resources-derive.test.ts`
Expected: FAIL.

- [x] **Step 3: Implement derivation and shrink `resources.ts`**

Move column/editor construction into `derive.ts`; keep only overrides in `resources.ts`; remove the dead Refine adapter tree and its tests. Delete the old hand-written label/editor maps, but keep every existing i18n entry.

- [x] **Step 4: Add the i18n coverage test**

Enumerate every resource and every non-hidden field; assert `${resource}.title` and `${resource}.${field.key}` exist in `zh-CN` and `en-US`. The test failure message lists the missing keys; add those entries in the same commit. Fallback to the field key is allowed only for a field explicitly marked `untranslated` in the override file.

- [x] **Step 5: Verify schema/UI accounting**

Assert `deriveResources(spec).length === spec.resources.length`, every visible field appears as a column, and every editor kind is one of the `EditorType` values. Run:

```text
pnpm --filter forge-admin-web test
pnpm --filter forge-admin-web typecheck
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add apps/forge-admin/web/src apps/forge-admin/web/tests
git commit -m "feat: derive admin resources from the stable schema and i18n"
```

### Checkpoint: after Tasks 4–6

- [x] Rust and web suites pass
- [x] Removing a binding fails at boot; adding a schema field changes the list without hand edits
- [x] Every visible field has a translated label (no raw-key fallback)
- [x] Human review before docs/release work

### Task 7: Narrative, Docs, and Gate Honesty (P1)

**Files:**
- Modify: `README.md`, `docs/README.md`, `docs/ROADMAP.md`, `docs/RELEASE.md`, `CHANGELOG.md`, `docs/FRONTENDS.md`
- Create: `scripts/check-docs-links.mjs`
- Create: `scripts/check-docs-links.fixtures/**` (valid + two invalid fixtures)
- Modify: `scripts/check-standards.ps1`, `scripts/check-standards.sh`
- Modify: `crates/tools/forge-cli/src/commands/check.rs`
- Modify: `scripts/ci.sh`
- Delete: `proto/forge/extension/v1/extension.proto` **only if** `git ls-files --error-unmatch` succeeds

**Interfaces:**
- `node scripts/check-docs-links.mjs` fails on dead relative links and on
  backticked repo paths that do not exist. It checks the **live-doc allowlist**
  (`README.md`, `docs/README.md`, `docs/ROADMAP.md`, `docs/RELEASE.md`,
  `docs/FRONTENDS.md`, `docs/superpowers/README.md`); `docs/archive/`,
  historical plans, and future-plan documents are excluded (those may reference
  files created by later plans).
- `node scripts/check-docs-links.mjs --fixture dead-link` / `--fixture dead-command` exits 1; the repo run exits 0.
- Standards gate reads `git ls-files` (tracked), not `Test-Path`, and no longer requires `apps/api-minimal` / `apps/worker` to appear in `Cargo.toml`.

- [x] **Step 1: Add the failing fixture-based docs gate**

Run: `node scripts/check-docs-links.mjs --fixture dead-link`
Expected: FAIL (fixture missing target).

- [x] **Step 2: Rewrite the story**

README first line: “Rust + Postgres 的类型化中后台底座：契约单源、编译期裁剪、fail-closed、单二进制”。ROADMAP drops blanket “完成”, lists 0.1.x/0.2 with evidence links; CHANGELOG stays a single `Unreleased`; `docs/README.md` indexes only live docs and says “single shell” (not “Five shells”); `docs/RELEASE.md` no longer cites demo-only `forge migrate check` as evidence; `docs/FRONTENDS.md` stops referring to the removed `ui-check.mjs` as a live command.

- [x] **Step 3: Make the gates honest**

If `git ls-files proto/forge/extension` is non-empty, `git rm` it; otherwise leave it. Switch standards to `git ls-files` and remove the deleted-crate Cargo needles. Wire the docs-link gate into `scripts/ci.sh`.

- [x] **Step 4: Verify docs and standards**

```text
node scripts/check-docs-links.mjs
powershell -File scripts/check-standards.ps1
```

Expected: PASS. **Do not tag here** — `v0.1.0` is created only at Final Checkpoint after Tasks 1–11.

- [x] **Step 5: Commit**

```bash
git add -A
git commit -m "docs: align product story and gates with shipped reality"
```

### Task 8: Login Lockout by (Username, IP) (P1)

**Files:**
- Modify: `crates/runtime/forge-auth/src/login_attempts.rs`
- Modify: `crates/runtime/forge-auth/src/service.rs`
- Modify: `crates/runtime/forge-auth/src/gateway.rs`
- Modify: `crates/runtime/forge-web/src/request.rs` (`peer: Option<SocketAddr>`)
- Modify: `crates/runtime/forge-web/src/extract.rs` (`PeerAddr` extractor)
- Modify: `crates/adapters/forge-web-axum/src/lib.rs` (populate `peer`)
- Modify: `crates/modules/forge-module-system/src/routes/auth.rs`
- Modify: every `RequestParts { .. }` literal (20 sites: `forge-web`,
  `forge-auth`, `forge-module-storage` tests) to set `peer: None`
- Test: `crates/runtime/forge-auth/tests/login_lockout.rs`, `crates/runtime/forge-web/tests/peer_extract.rs`

**Interfaces:**
- `fn attempt_key(username: &str, ip: Option<&str>) -> String` — `username + '\u{1f}' + ip.unwrap_or("-")`.
- `MAX_FAILURES = 5`, `LOCK_SECS = 15m`, `HARD_FAILURES = 10`, `HARD_LOCK_SECS = 60m`; `next_failure` applies the second tier when `failures >= HARD_FAILURES`.
- `AuthGateway::login_with_context(username, password, entry, client_ip: Option<&str>)`; `login` / `login_with_entry` delegate with `None` so existing call sites keep compiling.
- The login route reads `PeerAddr` from the request parts; forwarded headers are never trusted for lockout.

- [x] **Step 1: Write the failing lockout test**

Five failures from IP A lock `(user, A)`; a sixth failure from IP B must not be blocked; ten failures from IP A produce a 60-minute lock. Add an extractor test that `PeerAddr` is populated from the adapter.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-auth --test login_lockout && cargo test -p forge-web --test peer_extract`
Expected: FAIL (global per-user lock; no peer extractor).

- [x] **Step 3: Implement the key, tiers, and IP plumbing**

Keep the `LoginAttemptStore` string key and compose it in the auth service; add
the peer extractor and populate `RequestParts.peer` in the axum adapter; pass
the client IP from the route. Update the `RequestParts` literals in the same
commit so the workspace compiles.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-auth && cargo test -p forge-web`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-auth crates/runtime/forge-web crates/adapters/forge-web-axum crates/modules/forge-module-system
git commit -m "fix: key login lockout by username and client IP"
```

### Task 9: Graceful Shutdown Joins Every Role Task (P1)

**Files:**
- Modify: `apps/forge-admin/server/src/runtime.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Test: `apps/forge-admin/server/tests/role_shutdown.rs`

**Interfaces:**
- `RoleRuntime { worker: Option<(Cancellation, JoinHandle<()>)>, outbox: ..., scheduler: ... }`
- `pub struct ShutdownReport { pub joined: usize, pub timed_out: Vec<&'static str> }`
- `async fn shutdown(&mut self, grace: Duration) -> ShutdownReport` cancels every token, awaits every handle, records timeouts.
- `serve_http_or_idle` calls `shutdown()` after the cancellation signal and before returning.

- [x] **Step 1: Write the failing shutdown test**

Spawn a worker-like task that records cancellation and returns; call `shutdown(1s)`; assert the handle was joined and the cancellation was observed. Add a hung task and assert the report names the timeout without panicking.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test role_shutdown`
Expected: FAIL (no join handles).

- [x] **Step 3: Implement join tracking**

Store each `JoinHandle` next to its token in `RoleRuntime`; `shutdown` uses `tokio::time::timeout` per handle and returns a report. Do not spawn detached tasks in `start_*`.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-admin-server`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server
git commit -m "fix: join background roles on shutdown"
```

### Task 10: Security Audit Hard-Fail (P1)

**Files:**
- Modify: `scripts/security-audit.sh`, `scripts/security-audit.ps1`
- Create: `scripts/security-audit.self-test.sh`, `scripts/security-audit.self-test.ps1`
- Modify: `scripts/ci.sh`

**Interfaces:**
- Missing `cargo-audit` / `cargo-deny` → exit 1.
- Unreachable advisory DB → exit 1, unless `FORGE_SECURITY_AUDIT_OFFLINE=1` is set and `cargo audit --no-fetch` succeeds against a pre-fetched DB; even then, a missing DB is a failure.
- The obsolete `cargo tree -p forge-api-minimal` check is replaced by the Task 3 profile smoke (`/health` 200, `/admin/*` 404).

- [x] **Step 1: Write the failing self-test**

`scripts/security-audit.self-test.sh` stubs `cargo` / `cargo-deny` on `PATH` to simulate a missing tool and asserts the audit exits non-zero. Run it before the implementation.
Expected: FAIL (current script soft-skips).

- [x] **Step 2: Run RED**

Run: `bash scripts/security-audit.self-test.sh`
Expected: FAIL.

- [x] **Step 3: Remove soft-skips and replace the obsolete check**

Replace every `soft-skip` / `skipping ...` branch with an explicit error and exit 1; keep an explicit offline mode that still requires a DB. Update both PS1 and bash twins.

- [x] **Step 4: Verify**

Run: `bash scripts/security-audit.sh` and `bash scripts/security-audit.self-test.sh`
Expected: PASS with tools available; non-zero without them.

- [x] **Step 5: Commit**

```bash
git add scripts
git commit -m "fix: fail closed in the security audit"
```

### Task 11: Accessibility Closure (P1)

**Files:**
- Modify: `apps/forge-admin/web/src/layout/HeaderActions.tsx`
- Modify: `apps/forge-admin/web/src/layout/NotificationBell.tsx`
- Modify: `apps/forge-admin/web/src/i18n/LanguageSwitcher.tsx`
- Modify: `apps/forge-admin/web/src/layout/AdminLayout.tsx` (focus-visible rings)
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`, `en-US.ts` (`a11y.*` labels)
- Test: `apps/forge-admin/web/tests/a11y/controls.test.tsx`
- Create: `apps/forge-admin/web/tests/a11y/contrast.test.ts` (regression guard)

**Interfaces:**
- Every icon-only control has `aria-label={t("a11y.<control>")}`; decorative icons get `aria-hidden="true"`.
- `:focus-visible` rings remain on buttons, links, inputs, and selects.
- Contrast stays ≥ 4.5:1 in both themes; the test documents the current 12.90:1 / 5.89:1 values.

- [x] **Step 1: Write the failing accessible-name test**

Render `HeaderActions` with the test providers and assert `getByRole("button", { name: t("a11y.settings") })` and the notification/language buttons exist. Run:
`pnpm --filter forge-admin-web exec vitest run tests/a11y/controls.test.tsx`
Expected: FAIL (icon-only buttons have no accessible name).

- [x] **Step 2: Run RED**

Run the command above.
Expected: FAIL.

- [x] **Step 3: Add labels and keep the contrast guard**

Add the `aria-label` / `aria-hidden` attributes and the `a11y.*` dictionary entries. Do not change `--fa-muted`; the contrast test is a regression guard, not a fix target. Do not move login copy (already `auth.*`).

- [x] **Step 4: Verify**

Run:
```text
pnpm --filter forge-admin-web test
pnpm --filter forge-admin-web typecheck
```
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/web
git commit -m "fix: close accessibility acceptance gaps"
```

### Final Checkpoint

- [x] `cp .env.example .env` then set `POSTGRES_PASSWORD`, `REDIS_PASSWORD`, `FORGE_ADMIN_PASSWORD`, `FORGE_METRICS_TOKEN`; `docker compose up -d --build` on a clean clone → `/ready` 200
- [x] `cargo test --workspace --all-features` and `pnpm --filter forge-admin-web test` pass
- [ ] `scripts/ci.sh` green including docs-link, registry matrix, and hard-fail security audit
- [x] `api-minimal` serves `/health` and 404s `/admin/*`; `--role worker` binds no listener
- [x] Every icon-only control has an i18n `aria-label`; contrast ≥ 4.5:1
- [x] Create tag `v0.1.0` **here** (after Tasks 1–11); hand off to 0.2:
      module ecosystem (Plan 2, after Plan 1) + AdminResourceSpec-only MCP (Plan 3B Tasks 6–7)

**Review correction (2026-12-05):** the tag is historical; the two unchecked
items were later documented as deferred in the acceptance baseline and are not
evidence of a green full gate.
