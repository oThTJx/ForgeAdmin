# Forge

Rust admin kernel + shippable product **Forge Admin**.

```text
apps/forge-admin/          ← product (API + Refine web + builtin plugins)
plugins/                   ← business / sample plugins (not framework)
crates/
  kernel/                  ← composition primitives
  runtime/                 ← web/data/auth/admin-runtime/jobs/…
  adapters/                ← axum, postgres
  plugins/                 ← forge-plugin-api contract only
  umbrella/forge           ← feature-gated re-exports
  tools/forge-cli          ← optional `forge new app` scaffold
examples/                  ← capability slices (not the product)
deploy/                    ← compose + API Dockerfile + Jenkins
docs/                      ← architecture / roadmap / archived research
scripts/                   ← CI and smoke gates
```

## Product (recommended)

```bash
cp .env.example .env          # set FORGE_ADMIN_PASSWORD, POSTGRES_PASSWORD, REDIS_PASSWORD, FORGE_METRICS_TOKEN
docker compose up -d --build  # → Web :5180, API :3020
```

Local:

```bash
docker compose up -d postgres
export FORGE_DATABASE_URL=postgres://postgres:$POSTGRES_PASSWORD@127.0.0.1:5432/forge
export FORGE_ADMIN_PASSWORD='your-strong-pass1'
cargo run -p forge-admin-server
cd apps/forge-admin/web && npm install && npm run dev   # :5180
```

Login: username `admin`, password = `FORGE_ADMIN_PASSWORD`. Entry `admin`.

Details: [`apps/forge-admin/README.md`](apps/forge-admin/README.md).

## Examples (not production)

```bash
cargo run -p golden-path   # Auth + AdminRuntime HTTP slice → :3010 (CI smoke)
cargo run -p forge-api     # umbrella crate consumer proof
```

Product UI is only `apps/forge-admin/web` on `:5180`.

## Layout rules

| Put here | Do not put here |
|----------|-----------------|
| New capability → `crates/runtime/` | Business plugins in `runtime/` |
| New DB/HTTP driver → `crates/adapters/` | Second Admin SPA under `examples/` |
| Product builtin plugin → `apps/forge-admin/plugins/` | Business plugins under `crates/` |
| Business / sample plugin → `plugins/` | Plugin contract mixed with product code |
| Deployables → `apps/` + `deploy/` | Deploy config scattered at repo root only |

## Commands

```bash
cargo test --workspace
cargo run -p forge-admin-server
powershell -File scripts/check-dep-edges.ps1   # or bash scripts/check-dep-edges.sh
bash scripts/ci.sh
```

Docs: [`docs/STANDARDS.md`](docs/STANDARDS.md) (AI/human norms) · [`docs/`](docs/README.md) · [`AGENTS.md`](AGENTS.md) · crate map: [`crates/README.md`](crates/README.md) · deploy: [`deploy/README.md`](deploy/README.md)
