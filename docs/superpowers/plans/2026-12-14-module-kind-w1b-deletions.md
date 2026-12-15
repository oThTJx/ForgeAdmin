# Module Cleanup (W1b) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [x]`) syntax for tracking.

**Goal:** Delete `forge-module-orders`, delete `forge-module-affiliate`, and
remove the `distribution_hooks` contribution slot, so the product has one
payment-settlement source and the framework aggregate no longer carries a
business plugin type.

**Architecture:** Removal only. No replacement module, no feature flag, no
deprecated re-export. Distribution installs its own default commission hook in
its own lifecycle; the framework aggregate loses the slot. Generated artifacts
(module registry, Admin schema, web spec) are regenerated in the same change.

**Tech Stack:** Rust workspace, `forge-assembly`, `forge-admin-server` wiring,
`scripts/*` validators, web spec generation.

**Spec:** `docs/superpowers/specs/2026-12-14-module-kind-app-scope-design.md`
**Decision:** `docs/ADR/030-module-kind-and-app-scope.md` §6

## Global Constraints

- No compatibility shim, no "keep for now" flag, no empty module directory.
- Removing Admin routes and permissions is a breaking API change: record it in
  `CHANGELOG.md`, `docs/UPGRADING.md`, `docs/STABILITY.md`.
- Regenerate `module_registry.generated.rs`, the Admin schema JSON and
  `web/src/spec/generated.ts` in the same change; never hand-edit them.
- Do not touch W2 behavior (mall/distribution sync calls) in this wave; only
  delete the hook slot and the two modules.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Delete `forge-module-orders`

- [x] Delete `crates/modules/forge-module-orders/`.
- [x] Root `Cargo.toml`: remove the workspace member and `[workspace.dependencies]`
      entry.
- [x] `modules.toml`: remove the orders row.
- [x] `bundles/admin.bundle.toml`: remove the orders row; update the bundle
      comment if it mentions orders.
- [x] `apps/forge-admin/server/Cargo.toml`: remove the `orders` feature and the
      optional dependency; remove `orders` from default features.
- [x] `apps/forge-admin/server/src/module_builds.rs`: remove
      `forge_module_orders`.
- [x] `apps/forge-admin/server/src/host.rs`: remove the orders settlement sink
      branch and any orders-specific seed/service reference (grep the module id
      and crate name; there are resolver/sink and startup references).
- [x] `apps/forge-admin/server/src/openapi/mod.rs`: remove the orders module id
      from the surfaced list.
- [x] `apps/forge-admin/server/src/openapi/admin_crud.rs`: remove the
      `#[cfg(feature = "orders")]` contribution block.
- [x] `apps/forge-admin/server/src/database/seeders/samples.rs`: remove the
      orders sample seed and its version marker; keep the crm branch intact.
- [x] `apps/forge-admin/server/src/wiring/menu_seeds_fixture.rs`: remove the
      orders fixture entry.
- [x] Run `node scripts/generate-module-registry.mjs`.

### Task 2 — Delete `forge-module-affiliate`

- [x] Delete `crates/modules/forge-module-affiliate/`.
- [x] Root `Cargo.toml`: remove member and dependency.
- [x] `modules.toml`: remove the affiliate row.
- [x] `bundles/commerce.bundle.toml`: remove the affiliate row and the comment
      that says affiliate builds on distribution.
- [x] `apps/forge-admin/server/Cargo.toml`: remove the `module-affiliate`
      feature and dependency; remove it from default features.
- [x] `apps/forge-admin/server/src/module_builds.rs`,
      `module_registry.generated.rs` (regenerate),
      `openapi/mod.rs`, `openapi/admin_crud.rs`,
      `wiring/menu_seeds_fixture.rs`: remove affiliate references.
- [x] Regenerate the module registry.

### Task 3 — Remove the `distribution_hooks` slot

- [x] `crates/compose/forge-assembly/src/contributions.rs`: remove the
      `distribution_hooks` field, its merge branch and its uniqueness
      validation; remove the `forge_module_distribution_api` import and the
      `forge-module-distribution-api` dependency from
      `crates/compose/forge-assembly/Cargo.toml`.
- [x] `apps/forge-admin/server/src/wiring/modules.rs`: remove both
      `distribution_hooks` install blocks.
- [x] `crates/modules/forge-module-distribution/src/lib.rs`: stop contributing
      `distribution_hooks`; install `DefaultCommissionHook` in the module's own
      register/start for both the memory and network services (the memory
      constructor already sets hooks; make the product path do the same).
- [x] Confirm no `distribution_hooks` symbol remains:
      `grep -rn "distribution_hooks" crates apps` returns nothing.

### Task 4 — Scripts, fixtures and matrices

- [x] `scripts/check-standards.ps1` / `.sh`: remove orders and affiliate from
      expected module lists and required-symbol checks.
- [x] `scripts/check-dep-edges.ps1`: remove the orders/affiliate exceptions.
- [x] `scripts/check-registry-matrix.ps1` / `.sh`: drop both modules.
- [x] `scripts/check-admin-frontends.mjs`: drop the removed spec ids.
- [x] `scripts/check-strip-matrix.ps1` and its fixtures: drop affiliate/orders.
- [x] `scripts/check-canonical-architecture.*`: drop the sample references.
- [x] `scripts/check-modules.fixtures/**`: remove both modules from
      `registry.txt`, `modules.toml`, bundle and Cargo fixtures.
- [x] `crates/tools/forge-cli` inspect/doctor tests and fixtures: drop both
      modules.

### Task 5 — Tests

- [x] Delete `crates/modules/forge-module-orders/tests/*` and
      `crates/modules/forge-module-affiliate/tests/*` with their crates.
- [x] `apps/forge-admin/server/tests/`: update `transactional_events`,
      `host_services_required`, `seed_startup`, `seed_defaults`,
      `capability_preflight`, `rbac_menu_coverage`, `admin_spec_coverage`,
      `strip_matrix` to drop the removed modules and adjust expected counts.
- [x] `crates/kernel/src/module/graph.rs` fixture and
      `crates/compose/forge-compose/tests/*`: replace orders with an existing
      module as the fixture.
- [x] `crates/contracts/forge-contracts/tests/*`,
      `crates/runtime/forge-assistant/tests/*`,
      `crates/adapters/forge-data-postgres/tests/pg_migration_checksum.rs`,
      `crates/runtime/forge-data/tests/migration_checksum.rs`: drop orders
      migration expectations.
- [x] `apps/forge-admin/web/tests/spec/conformance.ts`: drop removed spec ids.

### Task 6 — Regenerate artifacts and docs

- [x] `node scripts/generate-module-registry.mjs`
- [x] Export the Admin schema:
      `cargo run -p forge-admin-server --bin export-admin-schema --features module-ai -- apps/forge-admin/web/src/spec/admin-schema.json`
- [x] `pnpm generate:admin-spec` to refresh `web/src/spec/generated.ts`.
- [x] `crates/modules/README.md`: remove the orders row; keep crm as App (the
      Sample wording is corrected in W1a Task 6).
- [x] `docs/STANDARDS.md`, `docs/TESTING.md`, `docs/ROADMAP.md`,
      `docs/ADR/022-*`: remove orders/affiliate from examples and lists.
- [x] `CHANGELOG.md`, `docs/UPGRADING.md`, `docs/STABILITY.md`: record the
      removed Admin routes, permissions, seed rows and menu entries.

### Task 7 — Acceptance

- [x] `cargo check --workspace --all-features`
- [x] `cargo test -p forge-admin-server` (focused suites listed in Task 5)
- [x] `cargo test -p forge-compose -p forge-kernel -p forge-contracts`
- [x] `powershell -File scripts/check-standards.ps1`
- [x] `powershell -File scripts/check-dep-edges.ps1`
- [x] `powershell -File scripts/check-registry-matrix.ps1`
- [x] `node scripts/check-admin-frontends.mjs`
- [x] `grep -rn "forge-module-orders\|forge-module-affiliate\|distribution_hooks" Cargo.toml crates apps bundles modules.toml` returns nothing.
- [x] Admin profile boots with `base + admin + commerce`; the mall and
      distribution menus are present, orders/affiliate menus are gone.

## Risks

- Seed and spec tests assert counts; update them from the regenerated artifacts,
  never by hand-guessing numbers.
- Removing permissions can leave stale role rows in existing databases. Record
  the operator step in `UPGRADING.md`; do not add a cleanup shim.
- `distribution_hooks` removal changes the framework aggregate shape; any
  downstream test constructing `ModuleContributions::default()` must still
  compile after the field removal.
