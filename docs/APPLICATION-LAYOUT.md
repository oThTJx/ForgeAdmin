# Application layout

Forge keeps platform ownership under `crates/` and uses a Laravel-Rust-*inspired*
layout only for application hosts and templates. This is not a root-directory
clone of Laravel Rust.

## Platform tree (authoritative)

```text
crates/
  kernel/       composition, DI, lifecycle, configuration
  contracts/    stable wire shapes and ports
  runtime/      reusable behavior
  adapters/     Axum, Postgres, Redis, S3, etc.
  capabilities/ core Admin modules
  extensions/   extension infrastructure
apps/
  forge-admin/          # product
    server/             # API assembly
    extensions/         # product business features (not inside server/)
    web/                # single Ant Design Pro frontend
      src/spec/         # admin schema contract
      src/admin/        # admin runtime (+ react adapters)
```

Rules:

- `crates/**` never depends on `apps/**`.
- Only `apps/<host>/server` assembles modules and business extensions.
- Business extensions remain under `apps/<host>/extensions/`.
- Product frontend is a single package under `web/` with internal layers; no root `packages/`.
- Empty ceremonial directories are not created.

## Application-facing layout

Hosts and `templates/admin-app` use:

```text
apps/<host>/server/
  src/
    main.rs                  process entry only
    app.rs                   configure modules, routes, providers, middleware
    config/                  typed host configuration
    routes/                  explicit route registration (when non-trivial)
    http/
      handlers/              non-CRUD handlers grouped by feature
      middleware/            host-specific middleware (when needed)
    jobs/                    host job definitions and handlers
    events/                  host event names and constructors
    listeners/               host event handlers
    database/
      migrations.rs          host-owned frozen migration plan
      seeders/               named seed definitions
    runtime.rs               role orchestration
  tests/
```

Create a directory only when it has real code. Do not add placeholders for
unsupported conventions.

## Business extensions (feature-first)

```text
apps/<host>/extensions/<extension>/src/
  lib.rs
  resource.rs
  routes.rs
  jobs.rs
  events.rs
  listeners.rs
```

Omit unused files. Do not move business extension code into `server/`.

## Deliberate differences from Laravel Rust

| Laravel Rust convention | Forge decision |
|-------------------------|----------------|
| `src/models` backed by an ORM | Use `AdminResourceSpec` and providers; **No ORM** |
| `resources` and Inertia pages | Keep independent `apps/<host>/web` SPA |
| `public/build` and `bootstrap/ssr` | Owned by each frontend shell; no SSR directory |
| Global `services/` | Prefer feature modules; `services/` only for cross-feature adapters |
| `src/console/mod.rs` schedule | Keep process-role runtime and persisted schedules |

## Product host adoption

1. `main.rs` stays thin; assembly lives in `app.rs` / `runtime.rs`.
2. Extract demo jobs, non-Admin HTTP handlers, and listeners into documented modules.
3. Keep migration SQL text and checksums unchanged when moving registration code.
4. Named seeders live under `database/seeders/`; see [UPGRADING.md](UPGRADING.md).
5. Templates demonstrate the registration surface without implying Inertia or ORM.
