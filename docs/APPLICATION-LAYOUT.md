# Application layout

Forge keeps platform ownership under `crates/` and uses a thin Profile host layout
under `apps/`. Vocabulary: Module / Bundle / Profile / Seam / Contribution
([ADR-021](ADR/021-module-bundle-profile.md)).

## Platform tree (authoritative)

```text
crates/
  kernel/       Module, DI, lifecycle, Contribution
  compose/      Bundle/Profile TOML resolve + seam preflight
  contracts/    stable wire shapes and ports
  runtime/      reusable behavior
  adapters/     Axum, Postgres, Redis, S3, etc.
  modules/      all first-class Modules (system/task/storage/orders/crm)
bundles/        TOML-only bundles
apps/
  forge-admin/          # Admin Profile
    profile.toml
    server/             # thin assembly + catalog
    web/                # single Ant Design Pro frontend
      src/spec/         # admin schema contract
      src/admin/        # admin runtime (+ react adapters)
  api-minimal/          # non-Admin Profile
  worker/               # jobs-only Profile
```

Rules:

- `crates/**` never depends on `apps/**`.
- Profile hosts assemble via `forge_compose` + `ModuleApp`; no Extension worldview.
- Business Modules live in `crates/modules/`, not inside `server/src`.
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
      migrations.rs          profile-owned frozen migration plan
      seeders/               named seed definitions
```

Create a directory only when it has real code.

## Deliberate differences from Laravel Rust

| Laravel Rust convention | Forge decision |
|-------------------------|----------------|
| `src/models` backed by an ORM | Use `AdminResourceSpec` and providers; **No ORM** |
| `resources` and Inertia pages | Keep independent `apps/<host>/web` SPA |
| Feature folders inside HTTP controllers | Modules contribute routes; host only nests middleware |
