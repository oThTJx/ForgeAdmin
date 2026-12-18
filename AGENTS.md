---
audience: developer
status: active
title: Agent guide (Forge)
---

# Agent guide (Forge)

Normative detail: [`docs/STANDARDS.md`](docs/STANDARDS.md).
Shape choice: [`docs/AUTHORING.md`](docs/AUTHORING.md).
Module how-to: [`docs/MODULE-AUTHORING.md`](docs/MODULE-AUTHORING.md).

See also [`docs/ADR/021-module-bundle-profile.md`](docs/ADR/021-module-bundle-profile.md),
[`docs/ADR/022-contribution-contract-metadata.md`](docs/ADR/022-contribution-contract-metadata.md),
[`docs/ADR/025-rust-native-runtime-boundaries.md`](docs/ADR/025-rust-native-runtime-boundaries.md),
[`docs/ADR/028-rbac-role-model.md`](docs/ADR/028-rbac-role-model.md),
[`docs/ADR/029-member-authenticated-route-class.md`](docs/ADR/029-member-authenticated-route-class.md),
[`docs/ADR/030-module-kind-and-app-scope.md`](docs/ADR/030-module-kind-and-app-scope.md),
[`docs/ADR/031-foundational-multi-tenancy.md`](docs/ADR/031-foundational-multi-tenancy.md),
and [`docs/ADR/034-product-editions.md`](docs/ADR/034-product-editions.md).

## Hard rules

- Vocabulary: **Module / Bundle / Profile / Seam / Contribution** only (no Extension worldview). Capability contract metadata is **Contribution-carried and subordinate** (ADR-022) — not a sixth top-level noun; Tool is a ProjectionKind.
- First-class modules → `crates/modules/<kind>/forge-module-*` (`<kind>` ∈ platform/app/hosted/internal; Cargo name = leaf directory; id = `forge.module.*`). Composition → `crates/compose/` + `bundles/`.
- Forbidden trees: root/`crates`/`apps` `plugins/`, `capabilities/`, `extensions/`, `forge-extension-*`, `forge-plugin-*`.
- Assemble only in thin Profile hosts under `apps/*` via `forge_compose` + `ModuleApp` / `ModuleRegistration`.
- Seam `provides`/`requires` drive activation topo (and compose preflight). Catalog `describe` must use real `Module::descriptor` — no hand-written second map.
- Profile enable without Cargo feature → **fail closed**. Feature only trims the binary.
- Product SKU = Profile `[compile].features` (ADR-034): platform console lives under `forge-module-system` `platform-console` (host `module-console`); product SKUs compile it out. Frontend pages activate only via generated `bundled-pages.ts` — do not restore `import.meta.glob` full page discovery. Trim management surfaces only; keep tenant/product kernel mechanics.
- Contributions only (Menu / Permission / Router / PublicRouter / MemberRouter / AdminResource / ResourceProvider / Migration / JobHandler). Runtime assembly must go through `ModuleApp`/contributions; modules may expose **side-effect-free static metadata helpers** needed before service construction (`migration_fragments()`, `contributed_*`, resource/menu/route definitions used by codegen, OpenAPI export and tests). Such helpers must not build or mount a host runtime themselves. Member routes use Bearer-only `MemberPrincipal` (ADR-029).
- Contributions merge through the fixed typed `forge_assembly::ModuleContributions` aggregate. Do not reintroduce `TypeId -> Box<dyn Any>` contribution bags.
- Typed startup services: host `HostServices` + Axum `State`/`FromRef`. No `forge_kernel::di` / `Inject` / TypeId locator. ModuleApp is lifecycle-only (`register` → `start` → `finish`).
- Axum owns production HTTP matching. Build a native Axum route tree from route metadata; do not reintroduce linear pattern scanning into the request path.
- Module discovery is an explicit Cargo-feature-gated host registry. Do not reintroduce hidden link-time inventory registration.
- Generate and drift-check the explicit host registry from `modules.toml`; do not hand-edit the generated module table.
- TanStack Query owns page-resource caching and invalidation. New page surfaces use explicit query keys; do not add another resource cache.
- Prefer conventions + AI-authored code; do not revive `forge generate` / `--wire`. `forge new app` is optional host scaffold only.
- `apps/forge-admin` = Admin profile (`server` + single `web`) and the **only** product host binary. Frontend: `app → layout → ui → runtime → core → spec` with pages in `web/src/modules`. Layer rules enforced by `dependency-cruiser` (`check:layers`). No root `packages/`, no multi-shell `web-*`.
- Additional profiles: `apps/api-minimal`, `apps/worker` are **profile directories only** (no separate `main.rs`); prove the base is not Admin-only via `--profile` / `--role`.
- Do not add: Temporal History embed, mini Langfuse, mini ORM, second HTTP framework as product features.
- Standards carry invariants and decision criteria only; mutable facts (widths, enum lists, field lists) live in code single sources; incident-only exceptions go to ADRs or regression tests.
- Complex business modules split by change boundary, not by file size: each sub-domain owns its invariants, ports, adapters, routes, permissions and migration fragment; domain rules stay I/O-free; a port serves one role; multiple backends for one port require shared parameterized contract tests. See [`docs/DOMAIN-STRUCTURE.md`](docs/DOMAIN-STRUCTURE.md).
- Schema changes are versioned migrations only: SQL under `<owner>/src/migrations/` (`0001_baseline.sql` frozen, later `NNNN_*.sql`), never edit applied versions; the host plan/runner lives in `apps/forge-admin/server/src/database/schema.rs` and `apps/forge-admin/server/src/database/runner.rs`. See [`docs/MIGRATIONS.md`](docs/MIGRATIONS.md) and ADR-033.
- Business domains live in `crates/modules/<kind>/forge-module-*` (Module/App); `apps/*` is thin assembly, never domain logic or business tables.
- After structural changes: `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1` (plus `node scripts/check-admin-frontends.mjs` for frontend).
- After docs changes: `node scripts/check-docs-links.mjs`, `node scripts/check-docs-claims.mjs`, `node scripts/check-docs-meta.mjs` (live docs need `audience` + `status: active` + `title`; ADRs need `Status:` + `Date:` and an index row).

## Product

- Host package: `forge-admin-server` (bin `forge-admin`); UI at `apps/forge-admin/web` (`:5180`) — see [`docs/FRONTENDS.md`](docs/FRONTENDS.md)
- Core modules: `system` / `task` / `storage` / `messaging` / `integrations`; sample business module `crm`; Admin profile also enables `member` / `payment` / `distribution` / `mall` / `cms` / `ai` / `settings` (`base` + `admin` + `commerce` bundles); `case-analysis` / `assistant` stay optional — see `modules.toml`
- AI surfaces (`assistant`, `agent-run`, `mcp-http`) are **opt-in Cargo features**; profile flags alone do not compile them in

## Docs map

| Doc | Use |
|-----|-----|
| `docs/STANDARDS.md` | Norms (authoritative “how”) |
| `docs/ADR/README.md` | Decision index (status, date, one-line decision) |
| `docs/DOMAIN-STRUCTURE.md` | Complex-module sub-domain boundaries and refactor criteria |
| `docs/GETTING-STARTED.md` | First boot, local stack, initial verification |
| `docs/CONFIGURATION.md` | Env vars, Profile/Bundle precedence, feature matrix |
| `docs/AI-COLLABORATION.md` | AI session protocol, evidence, docs impact, handoff |
| `docs/AI-PLATFORM.md` | Assistant, model gateway, KB, MCP, durable runs |
| `docs/MIGRATIONS.md` | Versioned migrations, expand-contract, migrate modes/CI gates |
| `docs/TESTING.md` | Focused tests, integration suites, release evidence |
| `docs/TROUBLESHOOTING.md` | Boot, DB, frontend, AI, HTTP, realtime failures |
| `docs/USER-GUIDE.md` | Operator-facing product workflows |
| `docs/ADR/021-module-bundle-profile.md` | Composition decision (five top-level nouns) |
| `docs/ADR/022-contribution-contract-metadata.md` | Capability = Contribution-carried subordinate metadata |
| `docs/ADR/025-rust-native-runtime-boundaries.md` | Axum routing, singleton services, TanStack Query authority |
| `docs/PLATFORM-CONTRACTS.md` | Contract ownership + dependency-layer authority |
| `docs/FRONTENDS.md` | Product web layout, ports, e2e |
| `docs/COMMERCE.md` | Single/multi merchant commerce model, order lifecycle, settlement |
| `docs/CMS.md` | Pages, banners, announcements and public/member content reads |
| `docs/DISTRIBUTION.md` | Member referral tree, 2-tier commission, frozen release, withdrawals |
| `docs/ARCHITECTURE.md` | One-page map |
| `PRODUCT.md` | Shared product brief (users, brand, principles) |
| `docs/ROADMAP.md` | Priorities |
| `docs/STABILITY.md` | API grades |
| `docs/UPGRADING.md` | Format / ledger upgrades |
| `docs/ops/*` | Runbooks, dashboards, backup, multi-tenancy, enterprise auth, audit, search, OpenAPI clients |
| `CONTRIBUTING.md` / `SECURITY.md` | Contribution workflow / private vulnerability reporting |
| `docs/archive/` | Historical research only |
