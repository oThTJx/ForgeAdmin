# Release Readiness and Contract Fidelity Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` in this session. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make a clean clone boot (`docker compose up --build` → `/ready` 200), make profile/catalog/Admin contract single-sourced, and stop shipping doc claims the code does not back.

**Architecture:** Resolve profiles from embedded TOML (with a directory override), register Modules at link time instead of a hand-written catalog, assemble every Profile from `resolved.modules`, validate DI dependencies before the listener binds, derive the Admin resource table from `admin-schema.json`, and align docs/gates with reality.

**Tech Stack:** Rust 1.85+, Tokio, Axum adapter, Postgres/sqlx, `inventory`, serde_json, React 18, TypeScript, Ant Design Pro, Vitest, PowerShell/ bash CI twins.

**Spec:** `docs/superpowers/specs/2026-12-04-comprehensive-review-remediation.md`

**Follow-on:** `docs/superpowers/plans/2026-12-04-module-ecosystem-plan.md` (0.2) starts after this plan's Tasks 1–3 and 6 pass their checkpoints.

**Status:** v2. Replaces the v1 claim of completion. v1 status re-checked
against `0b4ae4b` + working tree (2026-12-04):

| v1 item | Actual | Covered by (v2) | Evidence |
|---|---|---|---|
| 1 CRLF invariance | Done | — | `pnpm --filter forge-admin-web test` (schema suite); `.gitattributes` tracked in `0b4ae4b` |
| 2 Remove Extension worldview | Done | — | `git ls-files proto` empty; standards gate rejects the path |
| 3 Dashboard aggregates | Done | — | aggregate endpoint + charts |
| 4 Typed filters + saved views | **Partial** | Task 6 (schema-driven UI); saved-view sharing deferred to 0.3 | filters done; saved views are localStorage-only, sharing unused |
| 5 Non-Admin Modules | **Partial** | **Task 3** (single host + profile assembly) | `forge-module-health` / `forge-module-worker` tracked; hosts still hard-code modules; `api-minimal` takes then discards the `/health` router |
| 6 Accessibility + product docs | **Partial** | **Task 9** (a11y) + Task 7 (docs) | dark muted ≈2.5:1; icon-only buttons lack `aria-label`; login copy is hard-coded |
| 7 Cleanup | **Not done** | Task 7 | local `packages/`, `templates/`, `examples/golden-path-ui/dist` still present |

## Global Constraints

- Rust MSRV 1.85; no new HTTP framework, no second ORM, no second Admin SPA.
- A released binary must resolve profiles without the repository tree; `FORGE_PROFILE_DIR` wins over embedded.
- Module id is `forge.module.*`; the link-time registry is the only descriptor source.
- Unknown module or missing Cargo feature fails at startup, never silently skips.
- `AdminResourceSpec` is Stable v1: additive changes only; checksum drift still fails CI.
- Every behavior change starts with a failing test (RED before GREEN).
- No public host-assembly free functions may be added back to Modules.
- Docs may not claim a gate that does not run in `scripts/ci.sh`.

## Review Focus

- A binary copied to `/usr/local/bin` with no repo still boots.
- A profile row whose Module was not compiled fails at boot with the module id in the error.
- A missing Shared binding fails `host::build` before the TCP listener binds.
- A field added in Rust appears in the Admin list without editing `resources.ts`.
- A CJK search term survives percent-decoding end to end.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Link-time registration misses a Module under some link modes | High | CI asserts compiled id set == expected set per feature matrix |
| Embedded profile makes config changes require a rebuild | Med | `FORGE_PROFILE_DIR` override first, embedded as fallback |
| Schema-derived UI degrades exotic fields | Med | Per-resource override escape hatch, tested to win |
| Boot-time DI validation rejects optional services | Med | Only `required` bindings are validated; optional ones tagged |
| Touching migrations during release work | High | No migration text edits in this plan; schema changes go through new versions |

## Open Questions

- crates.io publication for `forge-kernel` / `forge-contracts` — blocks only 1.0, not this plan.
- Whether `src/pages/*` thin wrappers survive Task 6 — decided: keep wrappers, delete dead adapters only.

---

### Task 1: Embedded Profile Resolution (P0)

**Files:**
- Create: `crates/compose/forge-compose/src/embedded.rs`
- Modify: `crates/compose/forge-compose/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/main.rs`
- Test: `crates/compose/forge-compose/tests/embedded.rs`, `apps/forge-admin/server/tests/profile_boot.rs`

**Interfaces:**
- Consumes: `forge_compose::{resolve_profile, dump_profile}`; parse TOML in `embedded.rs` with `toml::from_str`.
- Produces: `EmbeddedProfile { profile_toml: &'static str, bundles: &'static [(&'static str, &'static str)] }`
  and `resolve_embedded(embedded: EmbeddedProfile) -> Result<ResolvedProfile, ComposeError>`.
- Produces: host `load_resolved() -> Result<ResolvedProfile, String>` — `FORGE_PROFILE_DIR` first, embedded second.

- [ ] **Step 1: Write the failing embedded-resolution test**

```rust
let resolved = resolve_embedded(EmbeddedProfile {
    profile_toml: "name = \"t\"\nbundles = [\"base\"]\n",
    bundles: &[("base", "name = \"base\"\n[[modules]]\nid = \"system\"\nmodule = \"forge.module.system\"\nenable = true\n")],
}).unwrap();
assert_eq!(resolved.modules[0].module, "forge.module.system");
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-compose --test embedded`
Expected: FAIL — `resolve_embedded` not found.

- [ ] **Step 3: Implement `resolve_embedded`**

Parse the profile string, index bundles by `name`, reuse the existing `resolve_profile` merge/patch path; no filesystem access.

- [ ] **Step 4: Replace `repo_root()` in the host**

`include_str!` the profile and the four bundle files; default to embedded; when `FORGE_PROFILE_DIR` is set, read `<dir>/profile.toml` and `<dir>/bundles/*.bundle.toml`. Delete `fn repo_root()`.

- [ ] **Step 5: Add `--check-profile` and verify**

`main.rs` handles `--check-profile`: print `dump_profile` and exit 0. Test runs the built binary from `std::env::temp_dir()` and asserts exit 0.

Run: `cargo test -p forge-admin-server --test profile_boot`
Expected: PASS.

- [ ] **Step 6: Add the container smoke**

Create `scripts/check-admin-image.sh`: build `deploy/Dockerfile.api`, then run
`docker run --rm <image> --check-profile` and assert exit 0. Wire it into
`scripts/ci.sh` behind a `docker` availability check.

- [ ] **Step 7: Commit**

```bash
git add crates/compose/forge-compose apps/forge-admin/server scripts
git commit -m "fix: resolve profiles without the source tree"
```

### Task 2: Link-Time Module Registry (P0)

**Files:**
- Modify: `crates/compose/forge-compose/Cargo.toml` (add `inventory`)
- Create: `crates/compose/forge-compose/src/registry.rs`
- Modify: `crates/compose/forge-compose/src/lib.rs`
- Modify: `crates/modules/forge-module-*/src/lib.rs` (7 modules)
- Modify: `apps/forge-admin/server/src/catalog.rs`
- Test: `crates/compose/forge-compose/tests/registry.rs`, `apps/forge-admin/server/tests/catalog.rs`

**Interfaces:**
- Produces: `ModuleRegistration { id: &'static str, descriptor: fn() -> ModuleDescriptor, build: fn() -> Arc<dyn Module> }`.
- Produces: `compiled(id: &str) -> Option<&'static ModuleRegistration>` and `compiled_ids() -> Vec<&'static str>`.
- Produces: `forge_module_registration!(Type, "forge.module.x")` macro so each module submits one line.

- [ ] **Step 1: Write the failing registry test**

```rust
assert!(compiled("forge.module.system").is_some());
assert!(compiled("forge.module.nope").is_none());
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-compose --test registry`
Expected: FAIL.

- [ ] **Step 3: Implement the registry and submit from every Module**

Add `inventory::collect!`; each module crate adds `forge_module_registration!(SystemModule, forge_module_system::MODULE_ID);`. Types must be `Sync` (fn pointers only).

- [ ] **Step 4: Delete the hand-written catalog match**

`catalog::describe` delegates to `compiled(id).map(|r| (r.descriptor)())`; `require_feature` iterates every `resolved.modules` row and errors with the missing id. Remove `let _ = resolved;`.

- [ ] **Step 5: Verify feature fail-closed**

Run: `cargo test -p forge-admin-server --test catalog`
Expected: PASS; a profile row absent from the binary produces `module not compiled: <id>`.

- [ ] **Step 6: Commit**

```bash
git add crates/compose crates/modules apps/forge-admin/server
git commit -m "refactor: register modules at link time, drop hand-written catalog"
```

### Task 3: One Host Binary with Profiles (P0)

**Files:**
- Delete: `apps/api-minimal/src/main.rs`, `apps/worker/src/main.rs` (crates removed)
- Keep: `apps/api-minimal/profile.toml`, `apps/worker/profile.toml` (profiles only)
- Modify: `Cargo.toml` members, `apps/forge-admin/server/src/main.rs`, `src/app.rs`, `src/config.rs`
- Modify: `scripts/smoke-examples.ps1`, `scripts/check-dep-edges.ps1`
- Test: `apps/forge-admin/server/tests/profile_hosts.rs`

**Interfaces:**
- Consumes: Task 1 `resolve_embedded`, Task 2 `compiled`.
- Produces: CLI `--profile <path>` (default: embedded admin) and `--role <api|worker|scheduler|all>`.
- Produces: `fn build_from_profile(resolved: &ResolvedProfile) -> Result<ModuleApp, String>` in the host, used by every profile.
- Removes the three duplicate `main.rs` files; a new project adds a profile, not a host.

- [ ] **Step 1: Write the failing profile-host test**

Spawn the binary with `--profile apps/api-minimal/profile.toml --role api` on an
ephemeral port; assert `GET /health` returns 200. Spawn with `--role worker`;
assert no listener is bound and the resolved module set is `[forge.module.worker]`.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test profile_hosts`
Expected: FAIL — the flags and unified assembly do not exist.

- [ ] **Step 3: Implement profile and role selection**

Assemble from `resolved.modules` via the registry; take `RouterContribution` and
serve it only for HTTP roles. No hard-coded module sets.

- [ ] **Step 4: Delete the duplicate hosts**

Remove the two crates from the workspace; update smoke and dependency-edge
scripts to exercise profiles instead of packages.

- [ ] **Step 5: Verify**

```text
cargo run -p forge-admin-server -- --profile apps/worker/profile.toml --role worker --check-profile
cargo test -p forge-admin-server -p forge-compose
```

Expected: PASS; one host, three profiles.

- [ ] **Step 6: Commit**

```bash
git add apps Cargo.toml scripts
git commit -m "refactor: one host binary with profile and role selection"
```

### Checkpoint: after Tasks 1–3

- [ ] `cargo test -p forge-compose -p forge-admin-server` passes
- [ ] Binary copied outside the repo boots with `--check-profile`
- [ ] No duplicate host crates remain; profiles cover admin, api-minimal, worker
- [ ] Human review before contract/UI work

### Task 4: Declare Host DI Dependencies (P1)

**Files:**
- Modify: `apps/forge-admin/server/src/wiring/di.rs`
- Test: `apps/forge-admin/server/tests/di_missing_binding.rs`

**Interfaces:**
- Consumes: `ContainerBuilder::depend::<Consumer, Dependency>()` (already in kernel).
- Produces: every shared binding declares its consumers' dependencies so `ContainerBuilder::build()` validates a real graph.

- [ ] **Step 1: Write the failing missing-binding test**

Build a `ContainerBuilder` with `AdminRuntime` registered and its `Executor` dependency removed; assert `build()` returns `DiError::MissingDependency` (not a request-time 500).

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test di_missing_binding`
Expected: FAIL — `build()` succeeds without the dependency edge.

- [ ] **Step 3: Declare dependencies at each bind site**

Add `depend::<A, B>()` after the corresponding `bind*` calls (AdminRuntime→Executor, catalog→database, sessions→directory, jobs→outbox, etc.). Keep optional services out of the required set.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-admin-server`
Expected: PASS; removing any required binding fails at `host::build`.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/server
git commit -m "fix: validate host DI graph at build time"
```

### Task 5: Error Taxonomy and CJK Query Decoding (P1)

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/error.rs`
- Modify: `crates/runtime/forge-web-axum/src/lib.rs`
- Modify: `crates/runtime/forge-web/src/extract.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/error_mapping.rs`, `crates/runtime/forge-web/tests/query_decode.rs`

**Interfaces:**
- Produces: `fn from_sqlx(e: &sqlx::Error) -> AdminError` mapping SQLSTATE `23505 → Conflict`, `23503 → BadRequest`, connect/timeout → `Unavailable`.
- Produces: `AdminError::Unavailable(String) → WebError::Unavailable` — the variant does not exist today; add it as HTTP 503.
- Produces: `percent_decode(&str) -> String` decodes bytes first, then `String::from_utf8_lossy`.

- [ ] **Step 1: Write failing mapping and decode tests**

```rust
assert_eq!(status_for(sqlstate("23505")), 409);
assert_eq!(percent_decode("%E8%AE%A2%E5%8D%95"), "订单");
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-runtime --test error_mapping && cargo test -p forge-web --test query_decode`
Expected: FAIL (500 / mojibake).

- [ ] **Step 3: Implement the mapping and byte-accurate decoding**

Replace `AdminError::Message(e.to_string())` at SQL call sites with `from_sqlx`; fix `extract.rs`; make the axum adapter return the JSON envelope instead of `text/plain`.

- [ ] **Step 4: Verify**

Run the two focused suites plus `cargo test -p forge-web-axum`.
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime crates/runtime/forge-web crates/adapters/forge-web-axum
git commit -m "fix: classify SQL errors and decode UTF-8 queries"
```

### Task 6: Schema-Driven Admin Resources (P0)

**Files:**
- Create: `apps/forge-admin/web/src/admin/resources/derive.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/resources.ts` (overrides only)
- Modify: `apps/forge-admin/web/src/admin/index.ts`, `src/App.tsx`, `src/pages/crud-page.tsx`
- Delete: `apps/forge-admin/web/src/admin/react/**` and its tests
- Test: `apps/forge-admin/web/tests/admin/resources-derive.test.ts`

**Interfaces:**
- Consumes: `admin-schema.json` (`fields[].kind`, `visibility`, `labels`, `filters`, `permissions`).
- Produces: `deriveResources(spec: AdminSchema, overrides?: ResourceOverrides): ResourceMeta[]`.
- Produces: `ResourceOverrides` only for per-resource escape hatches (custom cell renderers, routes).

- [ ] **Step 1: Write the failing derivation test**

Fixture with 3 fields (`text`, `enum`, `bool`) where the enum is `visibility.list=false`; assert 2 columns, editor kinds `input`/`switch`, and label fallback to the field key.

- [ ] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web exec vitest run tests/admin/resources-derive.test.ts`
Expected: FAIL.

- [ ] **Step 3: Implement derivation and shrink `resources.ts`**

Move column/editor construction into `derive.ts`; keep only overrides in `resources.ts`; remove the dead Refine adapter tree and its tests.

- [ ] **Step 4: Verify schema/UI accounting**

Add an assertion that `deriveResources(spec).length === spec.resources.length` and that every visible field appears in a column.

Run: `pnpm --filter forge-admin-web test && pnpm --filter forge-admin-web typecheck`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src apps/forge-admin/web/tests
git commit -m "feat: derive admin resources from the stable schema"
```

### Checkpoint: after Tasks 4–6

- [ ] Rust and web suites pass
- [ ] Removing a binding fails at boot; adding a schema field changes the list without hand edits
- [ ] Human review before docs/release work

### Task 7: Narrative, Docs, and Gate Honesty (P1)

**Files:**
- Modify: `README.md`, `docs/README.md`, `docs/ROADMAP.md`, `docs/RELEASE.md`, `CHANGELOG.md`
- Create: `scripts/check-docs-links.mjs`
- Modify: `scripts/check-standards.ps1`, `scripts/check-standards.sh`
- Delete: `proto/forge/extension/v1/extension.proto` (via `git rm`)
- Modify: `crates/tools/forge-cli/src/commands/check.rs`
- Modify: `scripts/ci.sh`

**Interfaces:**
- Produces: `node scripts/check-docs-links.mjs` fails on dead relative links/commands.
- Produces: standards gate reads `git ls-files` (tracked), not `Test-Path`.

- [ ] **Step 1: Add the failing docs-link gate**

Run: `node scripts/check-docs-links.mjs`
Expected: FAIL on `docs/README.md` "Five shells" link and the missing `ui-check.mjs` references.

- [ ] **Step 2: Rewrite the story**

README first line: “Rust + Postgres 的类型化中后台底座：契约单源、编译期裁剪、fail-closed、单二进制”。ROADMAP drops blanket “完成”, lists 0.1.x/0.2 with evidence links; CHANGELOG collapses to one `Unreleased`; `docs/README.md` indexes only live docs; `docs/RELEASE.md` no longer cites demo-only `forge migrate check` as evidence.

- [ ] **Step 3: Make the gates honest**

`git rm` the proto; delete `TRACKED` leftovers (`packages/`, `templates/`, `examples/golden-path-ui/dist`); standards reads `git ls-files`; docs-link gate wired into `scripts/ci.sh`.

- [ ] **Step 4: Verify and tag**

```text
node scripts/check-docs-links.mjs
powershell -File scripts/check-standards.ps1
git tag v0.1.0
```

Expected: PASS, tag created.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "docs: align product story and gates with shipped reality"
```

### Task 8: Operational Safety (P1)

**Files:**
- Create: `docs/ops/BACKUP.md`
- Modify: `apps/forge-admin/server/src/runtime.rs`
- Modify: `crates/runtime/forge-auth/src/login_attempts.rs`, `src/service.rs`
- Modify: `scripts/security-audit.ps1`, `scripts/security-audit.sh`
- Test: `crates/runtime/forge-auth/tests/login_lockout.rs`

**Interfaces:**
- Produces: lockout key `(username, ip)`; backoff 5/15m → 10/60m.
- Produces: `RoleRuntime::shutdown()` awaits every spawned `JoinHandle`.
- Produces: security audit exits non-zero when tools or advisory DB are unavailable.

- [ ] **Step 1: Write the failing lockout test**

Five failures from IP A lock `(user, A)`; a sixth failure from IP B must not be blocked.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-auth --test login_lockout`
Expected: FAIL (global per-user lock).

- [ ] **Step 3: Implement double bucket, shutdown join, and hard-fail audit**

- [ ] **Step 4: Write the backup runbook**

`docs/ops/BACKUP.md`: pg_dump daily + WAL/PITR, restore drill steps, “two-phase migration” rule (add → backfill → switch reads → drop), RPO/RTO targets.

- [ ] **Step 5: Verify**

Run: `cargo test -p forge-auth && bash scripts/security-audit.sh`
Expected: PASS; audit fails closed without tools.

- [ ] **Step 6: Commit**

```bash
git add docs/ops apps/forge-admin/server crates/runtime/forge-auth scripts
git commit -m "fix: operational safety for release"
```

### Task 9: Accessibility Closure (P1)

**Files:**
- Modify: `apps/forge-admin/web/src/styles.css` (dark-theme muted token)
- Modify: `apps/forge-admin/web/src/layout/HeaderActions.tsx`, `src/layout/AdminLayout.tsx`
- Modify: `apps/forge-admin/web/src/pages/login.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`, `en-US.ts`
- Test: `apps/forge-admin/web/tests/a11y/contrast.test.ts`

**Interfaces:**
- `--fa-muted` in the dark theme reaches **≥ 4.5:1** against `--fa-bg` in both
  themes; light theme must not regress below 4.5:1.
- Every icon-only control has an `aria-label` sourced from i18n (`common.*`).
- Login copy uses `t("login.tagline")` / `t("login.hint")`; no literal strings.
- `:focus-visible` rings remain on buttons, links, inputs, and selects.

- [ ] **Step 1: Write the failing contrast test**

Parse the two custom properties from `styles.css`, compute the WCAG ratio, and
assert both themes are ≥ 4.5:1. Current dark ratio is ≈ 2.5:1.

- [ ] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web exec vitest run tests/a11y/contrast.test.ts`
Expected: FAIL on the dark pair.

- [ ] **Step 3: Fix tokens, labels, and copy**

Darken/lighten `--fa-muted` per theme; add `aria-label` to icon-only buttons;
move login copy into the i18n dicts. Do not remove the focus-visible rings.

- [ ] **Step 4: Verify**

Run: `pnpm --filter forge-admin-web test && pnpm --filter forge-admin-web typecheck`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web
git commit -m "fix: close accessibility acceptance gaps"
```

### Final Checkpoint

- [ ] `docker compose up -d --build` → `/ready` 200 (fresh clone)
- [ ] `cargo test --workspace --all-features` and `pnpm --filter forge-admin-web test` pass
- [ ] `scripts/ci.sh` green including docs-link and hard-fail security audit
- [ ] Dark muted text ≥ 4.5:1; icon-only buttons have `aria-label`; login copy is i18n
- [ ] Tag `v0.1.0` exists; hand off to 0.2 MCP plan
