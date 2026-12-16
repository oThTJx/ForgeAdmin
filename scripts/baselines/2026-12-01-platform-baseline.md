# Platform Refactor Baseline (2026-12-01)

Captured before Plans 01-06 begin. This document is the known-good reference for
commands, versions, and gates that must keep the Forge Admin product buildable
during the platform foundation rebuild.

## Rust

| Item | Value |
|------|-------|
| rustc | `1.98.0 (88d9e12ae 2026-08-18)` |
| cargo | `1.98.0 (797e8a9bc 2026-08-05)` |
| workspace `rust-version` | `1.85` |
| workspace version | `0.1.0` |
| edition | `2021` |

### CI-equivalent commands (from `scripts/ci.sh`)

| Command | Baseline status (2026-12-01 local) |
|---------|-------------------------------------|
| `cargo fmt --all --check` | PASS |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | Required by CI; not re-run for this capture (full workspace) |
| `cargo test --workspace --all-features` | Required by CI; not re-run for this capture (full workspace) |
| `powershell -File scripts/check-dep-edges.ps1` | PASS (`ADR-001 dependency edges OK (24 local packages).`) |
| `powershell -File scripts/check-standards.ps1` | PASS (`STANDARDS structural checks OK.`) |
| `bash scripts/ci-pg.sh` | Skips when `FORGE_DATABASE_URL` unset; runs ignored PG suites when set |
| `cargo check -p forge-admin-server` | PASS |
| `cargo test -p forge-admin-runtime --test p0_security --test sql_safety` | PASS (4 + 6) |

### Workspace members present at baseline (historical snapshot)

Captured pre-refactor. Post Plans 01–06 the workspace also includes
`forge-contracts`, `forge-config`, `forge-testkit`, extension host/remote,
workflow/agent-rig/storage adapters, Admin SDK packages, and templates. See
root `Cargo.toml` / `pnpm-workspace.yaml` for the live member list.

Baseline-era members included:

- `crates/kernel/forge-kernel`
- `crates/runtime/{forge-web,forge-data,forge-auth,forge-admin-runtime,forge-agent,forge-jobs,forge-obs}`
- `crates/adapters/{forge-web-axum,forge-data-postgres}`
- `crates/capabilities/{forge-module-system,forge-module-task,forge-module-storage}` (extension API has since moved under `crates/extensions/`)
- `crates/umbrella/forge`, `crates/tools/forge-cli`
- `apps/forge-admin/server` + host extensions `orders` / `crm`
- examples: `minimal-kernel`, `agent-cli`, `jobs-cli`, `forge-api`, `golden-path`

### Ignored PostgreSQL integration tests

Require `FORGE_DATABASE_URL` and `--ignored` (serialized via `scripts/ci-pg.sh`):

| Package | Test / file | Ignore reason |
|---------|-------------|----------------|
| `forge-admin-runtime` | `tests/pg_table_scope.rs` | `requires FORGE_DATABASE_URL` |
| `forge-admin-runtime` | `tests/pg_audit_log.rs` (`--features postgres`) | `requires FORGE_DATABASE_URL` |
| `forge-auth` | `tests/pg_auth_store.rs` (`--features postgres`) | `requires FORGE_DATABASE_URL` |
| `forge-data-postgres` | `tests/pg_integration.rs` (2 cases) | `requires FORGE_DATABASE_URL` |
| `forge-jobs` | `tests/pg_job_queue.rs` (5 cases, `--features postgres`) | `requires FORGE_DATABASE_URL` |
| `forge-module-system` | `tests/pg_catalog.rs` (`--features postgres`) | `requires FORGE_DATABASE_URL` |

`scripts/ci-pg.sh` invocation when URL is set:

```bash
cargo test -p forge-admin-runtime --features postgres -- --ignored --test-threads=1
cargo test -p forge-auth --features postgres -- --ignored --test-threads=1
cargo test -p forge-data-postgres -- --ignored --test-threads=1
cargo test -p forge-jobs --features postgres -- --ignored --test-threads=1
cargo test -p forge-module-system --features postgres -- --ignored --test-threads=1
```

## Frontend

| Item | Value |
|------|-------|
| Node (local capture) | `v24.19.0` |
| packageManager | `pnpm@11.22.0` |
| CI Node (`.github/workflows/ci.yml`) | `22` |
| Root package | `forge-admin-frontends` |

### Shell packages (self-contained; no shared frontend workspace package)

| Package name | Path | Dev port |
|--------------|------|----------|
| `forge-admin-web` | `apps/forge-admin/web` | 5180 |
| `forge-admin-web-shadcn` | `apps/forge-admin/web-shadcn` | 5181 |
| `forge-admin-web-vben` | `apps/forge-admin/web-vben` | 5182 |
| `forge-admin-web-soybean` | `apps/forge-admin/web-soybean` | 5183 |
| `forge-admin-web-tailadmin` | `apps/forge-admin/web-tailadmin` | 5184 |

### Frontend CI commands

```bash
corepack enable
corepack prepare pnpm@11.22.0 --activate
pnpm install --frozen-lockfile
pnpm --filter "./apps/forge-admin/**" run lint
pnpm --filter "./apps/forge-admin/**" run build
bash scripts/check-frontend-isolation.sh
```

| Command | Baseline status (2026-12-01 local) |
|---------|-------------------------------------|
| `bash scripts/check-frontend-isolation.sh` | PASS (`FRONTEND ISOLATION OK.`) |
| `pnpm lint` / `pnpm build` / `pnpm typecheck` | Required by CI / docs; not re-run for this capture |

## Security Baseline

### Authoritative gates

| Gate | Command | Notes |
|------|---------|-------|
| P0 security regressions | `cargo test -p forge-admin-runtime --test p0_security` | Field ACL, PATCH preserve hidden, audit authorization |
| SQL safety / fail-closed filters | `cargo test -p forge-admin-runtime --test sql_safety` | Empty field list drops filters/sort; unsafe identifiers dropped |
| Dependency edges (ADR-001) | `powershell -File scripts/check-dep-edges.ps1` (or `bash scripts/check-dep-edges.sh`) | No forbidden crate edges |
| Structural standards | `powershell -File scripts/check-standards.ps1` (or `bash scripts/check-standards.sh`) | Extension allowlist, no root `extensions/`, host wiring |
| Frontend isolation | `bash scripts/check-frontend-isolation.sh` | No cross-app imports / shared FE package |
| Platform baseline presence | `bash scripts/check-platform-baseline.sh` | This document must remain present with required headings |
| Full CI | `bash scripts/ci.sh` | fmt, clippy, test, edges, standards, optional PG, FE, compose, golden-path, shell syntax |

### Deny-by-default posture (current product)

- Unknown / undeclared authorization actions are denied.
- Field and row scope must be declared; undeclared paths fail closed where AdminRuntime applies `PermissionPolicy` / `secure_query`.
- Business extensions live under `apps/forge-admin/extensions/`; core allowlist only under `crates/capabilities/`.

### Capture notes

- Recorded on Windows host; shell scripts executed via `D:\software\Git\bin\bash.exe` (system `bash.exe` is the WSL launcher and is not usable here).
- Reference product binary package: `forge-admin-server` (bin `forge-admin`).
- Working tree already contained unrelated in-progress edits at capture time; this baseline documents **command inventory and known-good local spot checks**, not a claim that the dirty tree matches a clean CI green board.
