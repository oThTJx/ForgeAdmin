---
status: active
audience: developer
title: Forge Admin getting started
---

# Getting started

This guide takes a new developer from a clean checkout to a running Forge Admin
instance. For architecture and layout rules, read [`ARCHITECTURE.md`](ARCHITECTURE.md)
and [`STANDARDS.md`](STANDARDS.md) after the first successful boot.

## Prerequisites

Use the versions tracked in [`SUPPORTED-VERSIONS.md`](SUPPORTED-VERSIONS.md).
The practical minimum is:

- Rust 1.98+ with `rustfmt` and `clippy`
- Node.js 20.19+ and pnpm 11.22.0 (Corepack preferred)
- PostgreSQL 15+
- Docker Compose, recommended for the shortest path
- Redis 7, optional for session/cache/lockout acceleration

## Path A: Docker Compose

From the repository root:

```powershell
Copy-Item .env.example .env
```

Open `.env` and replace every `change-me-*` value. At minimum, set:

- `FORGE_ADMIN_PASSWORD`
- `POSTGRES_PASSWORD`
- `REDIS_PASSWORD`
- `FORGE_METRICS_TOKEN`
- `FORGE_MFA_PEPPER`
- `FORGE_API_KEY_PEPPER`
- `FORGE_INTEGRATIONS_PEPPER`

Then start the product stack:

```powershell
docker compose up -d --build
```

| Surface | Default URL |
|---------|-------------|
| Admin UI | `http://127.0.0.1:5180` |
| API | `http://127.0.0.1:3020` |
| Health | `http://127.0.0.1:3020/health` |
| Readiness | `http://127.0.0.1:3020/ready` (`checks.db` / `object_store` / `job_queue`) |

Sign in with username `admin` and the password from
`FORGE_ADMIN_PASSWORD`. The seed password is only used when the `admin` user does
not yet exist. Orders/CRM demo sample rows are opt-in via `FORGE_SEED_SAMPLES=1`
(default off).

Verify the API:

```powershell
Invoke-RestMethod http://127.0.0.1:3020/health
Invoke-RestMethod http://127.0.0.1:3020/ready
```

Day-2 ops: [ops/RUNBOOKS.md](ops/RUNBOOKS.md) · [ops/DASHBOARDS.md](ops/DASHBOARDS.md) ·
[ops/BACKUP.md](ops/BACKUP.md).

## Path B: Local API and web

Docker Compose reads `.env`; a directly launched Cargo process does not. Export
the required variables in the current shell.

Start PostgreSQL:

```powershell
docker compose up -d postgres
$env:FORGE_DATABASE_URL = "postgres://postgres:<password>@127.0.0.1:5432/forge"
$env:FORGE_ADMIN_PASSWORD = "<strong-password>"
```

Start the API in terminal 1:

```powershell
cargo run -p forge-admin-server
```

Start the web app in terminal 2:

```powershell
pnpm install
pnpm dev
```

The Vite development server proxies `/api` to the API on port `3020`.

On a Bash-capable host, the repository also provides a one-shot development
stack:

```bash
PG_BIN=/path/to/postgres/bin bash scripts/dev-admin-stack.sh
```

That script uses a disposable local development password and disables the login
captcha. Never reuse its defaults outside local development.

## First checks

Run these before changing code:

```powershell
cargo check -p forge-admin-server
pnpm typecheck
node scripts/check-docs-links.mjs
```

Check the resolved profile without starting the server:

```powershell
cargo run -p forge-admin-server --bin forge-admin -- --check-profile
cargo run -p forge-admin-server --bin forge-admin -- --list-modules
```

## Optional capabilities

Optional behavior is controlled by two separate switches:

1. Compile the code with a Cargo feature.
2. Enable the Module in a Bundle/Profile or the runtime policy in
   `apps/forge-admin/profile.toml`.

A policy section alone does not compile a feature. A compiled feature alone does
not enable a Module that is absent from the Profile. See
[`CONFIGURATION.md`](CONFIGURATION.md) for the full matrix.

Common examples:

```powershell
# Assistant + KB: compile the Module, then enable it via Profile
cargo run -p forge-admin-server --features module-assistant -- `
  --profile apps/forge-admin/profile.assistant.toml

# Read-only HTTP MCP endpoint
cargo run -p forge-admin-server --features mcp-http

# Durable agent runs
cargo run -p forge-admin-server --features agent-run

# Durable runs plus the optional case-analysis Proof tracer
cargo run -p forge-admin-server --features agent-run,module-case-analysis
```

## Next reading

- Product operations: [`USER-GUIDE.md`](USER-GUIDE.md)
- AI runtime and governance: [`AI-PLATFORM.md`](AI-PLATFORM.md)
- Configuration reference: [`CONFIGURATION.md`](CONFIGURATION.md)
- Tests and evidence: [`TESTING.md`](TESTING.md)
- Common startup failures: [`TROUBLESHOOTING.md`](TROUBLESHOOTING.md)
- Module and business change workflow: [`AUTHORING.md`](AUTHORING.md) and
  [`MODULE-AUTHORING.md`](MODULE-AUTHORING.md)
