# Forge

Rust admin kernel + shippable product **Forge Admin**.

```text
apps/forge-admin/          ← product host (API + 5 self-contained shells + host business plugins)
crates/
  kernel/                  ← composition primitives
  runtime/                 ← web/data/auth/admin-runtime/jobs/…
  adapters/                ← axum, postgres
  plugins/                 ← forge-plugin-api contract + core plugins (system/task/storage)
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
docker compose up -d --build  # → 5 UIs :5180-:5184, API :3020
```

Local:

```bash
docker compose up -d postgres
export FORGE_DATABASE_URL=postgres://postgres:$POSTGRES_PASSWORD@127.0.0.1:5432/forge
export FORGE_ADMIN_PASSWORD='your-strong-pass1'
cargo run -p forge-admin-server
pnpm install
pnpm dev                # Ant Design Pro :5180（其余见 docs/FRONTENDS.md）
# 或一键：PG(55432) + API(3020) + 五套前端
PG_BIN=/d/software/PostgreSQL/bin bash scripts/dev-admin-stack.sh
```

Login: username `admin`, password = `FORGE_ADMIN_PASSWORD`. Entry `admin`.

Details: [`apps/forge-admin/README.md`](apps/forge-admin/README.md).

## Examples (not production)

```bash
cargo run -p golden-path   # Auth + AdminRuntime HTTP slice → :3010 (CI smoke)
cargo run -p forge-api     # umbrella crate consumer proof
```

Product UIs: five interchangeable shells on `:5180-:5184` — see [`docs/FRONTENDS.md`](docs/FRONTENDS.md). Default is Ant Design Pro (`apps/forge-admin/web`).

## Layout rules

| Put here | Do not put here |
|----------|-----------------|
| New capability → `crates/runtime/` | Business plugins in `runtime/` |
| New DB/HTTP driver → `crates/adapters/` | Second Admin SPA under `examples/` |
| Core plugin → `crates/plugins/` (allowlist: api/system/task/storage) | Business plugins under `crates/` |
| Host business / customer plugin → `apps/forge-admin/plugins/` | Root-level `plugins/` |
| Frontend shell → `apps/forge-admin/web-*` | Cross-app imports / shared frontend workspace packages |
| Deployables → `apps/` + `deploy/` | Deploy config scattered at repo root only |

## Commands

```bash
cargo test --workspace
cargo run -p forge-admin-server
pnpm lint && pnpm typecheck && pnpm build   # all five frontends
bash scripts/check-frontend-isolation.sh    # no cross-app imports
bash scripts/e2e-admin.sh                   # needs dev-admin-stack.sh
powershell -File scripts/check-dep-edges.ps1   # or bash scripts/check-dep-edges.sh
bash scripts/ci.sh
```

Docs: [`docs/FRONTENDS.md`](docs/FRONTENDS.md) (five shells) · [`docs/STANDARDS.md`](docs/STANDARDS.md) (AI/human norms) · [`docs/`](docs/README.md) · [`AGENTS.md`](AGENTS.md) · crate map: [`crates/README.md`](crates/README.md) · deploy: [`deploy/README.md`](deploy/README.md)
