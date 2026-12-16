---
audience: developer
status: active
title: Application layout
---

# Application layout

Forge keeps platform ownership under `crates/` and uses a thin Profile host layout
under `apps/`. Vocabulary: Module / Bundle / Profile / Seam / Contribution
([ADR-021](ADR/021-module-bundle-profile.md)).

## Platform tree (authoritative)

```text
crates/
  kernel/       Module lifecycle, Seam topology, Contribution types (no DI)
  compose/      Bundle/Profile TOML resolve + seam preflight + assembly
  contracts/    stable wire shapes and ports
  runtime/      reusable behavior
  adapters/     Axum, Postgres, Redis, S3, etc.
  modules/      first-class Modules under platform|app|hosted|internal
bundles/        TOML-only bundles
apps/
  forge-admin/          # Admin Profile
    profile.toml
    server/             # thin assembly + catalog
    web/                # single Ant Design Pro frontend
      src/              # app→layout→ui→runtime→core→spec; pages in modules/
  api-minimal/          # non-Admin Profile
  worker/               # jobs-only Profile
```

Rules:

- `crates/**` never depends on `apps/**`.
- Profile hosts assemble via `forge_compose` + `ModuleApp`; no Extension worldview.
- Business Modules live in `crates/modules/<kind>/`, not inside `server/src`.
- Product frontend is a single package under `web/` with internal layers; no root `packages/`.
- Empty ceremonial directories are not created.

## Application-facing layout

Hosts use:

```text
apps/<profile>/
  profile.toml
  server/   (or crate root for thin profiles)
  src/
    main.rs                  process entry only
    catalog.rs               module_id → descriptor / enable
    host.rs / app.rs         resolve profile, ModuleApp, wiring
    config/                  typed host configuration
    http/ jobs/ events/ listeners/   when needed
    database/
      schema.rs / runner.rs  host migration plan and ledger
      migrations/            host SQL (versioned)
    seed/                    named seed definitions
```

Create a directory only when it has real code.

## Deliberate differences from Laravel Rust

| Laravel Rust convention | Forge decision |
|-------------------------|----------------|
| `src/models` backed by an ORM | Use `AdminResourceSpec` and providers; **No ORM** |
| `resources` and Inertia pages | Keep independent `apps/<host>/web` SPA |
| Feature folders inside HTTP controllers | Modules contribute routes; host only nests middleware |
