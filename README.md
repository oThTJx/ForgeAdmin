# Forge

Rust admin kernel + shippable product **Forge Admin**.

```text
apps/forge-admin/          ← product host (API + 5 self-contained shells + host extensions)
crates/
  kernel/                  ← composition primitives
  contracts/               ← forge-contracts
  runtime/                 ← web/data/auth/admin-runtime/jobs/…
  adapters/                ← axum, postgres
  capabilities/            ← core modules (system/task/storage)
  extensions/              ← forge-extension-api + host + remote
  umbrella/forge           ← feature-gated re-exports
  tools/forge-cli          ← check/doctor/schema/migrate/extension + optional `new app`
examples/                  ← capability slices (not the product)
templates/                 ← minimal-api / admin-app / worker-service scaffolds
deploy/                    ← compose + API Dockerfile + Jenkins
docs/                      ← architecture / upgrading / security / roadmap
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

### Object storage

- Default: `FORGE_STORAGE_DRIVER=local` (files under `FORGE_STORAGE_DIR`).
- S3: `cargo run -p forge-admin-server --features storage-s3` with
  `FORGE_STORAGE_DRIVER=s3` + `FORGE_S3_BUCKET`. Credentials come from the AWS
  credential chain only. Direct upload uses `POST /admin/files/upload-url` then
  `POST /admin/files/{intent_id}/complete` (presign TTL:
  `FORGE_UPLOAD_INTENT_TTL_SECS`, default 900). Completion verifies size before
  hashing. Configure bucket CORS for browser PUT. See
  [`docs/UPGRADING.md`](docs/UPGRADING.md) and
  [`docs/security/THREAT-MODEL.md`](docs/security/THREAT-MODEL.md).

Details: [`apps/forge-admin/README.md`](apps/forge-admin/README.md).

## Examples & templates (not production)

```bash
cargo run -p golden-path                 # Auth + AdminRuntime HTTP slice → :3010
cargo run -p forge-api                   # umbrella crate consumer proof
cargo run -p admin-agent                 # Admin list + Agent run-state
cargo run -p remote-extension-example    # remote ExtensionManifest only
powershell -File scripts/smoke-examples.ps1
powershell -File scripts/smoke-admin-platform.ps1
```

Copyable scaffolds: `templates/minimal-api`, `templates/admin-app`, `templates/worker-service` — see [`docs/UPGRADING.md`](docs/UPGRADING.md).

Product UIs: five interchangeable shells on `:5180-:5184` — see [`docs/FRONTENDS.md`](docs/FRONTENDS.md). Default is Ant Design Pro (`apps/forge-admin/web`).

## Layout rules

| Put here | Do not put here |
|----------|-----------------|
| New runtime capability → `crates/runtime/` | Business extensions in `runtime/` |
| New DB/HTTP driver → `crates/adapters/` | Second Admin SPA under `examples/` |
| Core module → `crates/capabilities/` (system/task/storage) | Business extensions under `crates/` |
| Host business / customer extension → `apps/forge-admin/extensions/` | Any `plugins/` tree |
| Frontend shell → `apps/forge-admin/web-*` | Cross-app imports / shared frontend workspace packages |
| Deployables → `apps/` + `deploy/` | Deploy config scattered at repo root only |

## Commands

```bash
cargo test --workspace
cargo run -p forge-admin-server
pnpm lint && pnpm typecheck && pnpm build   # all five frontends
# Windows (preferred on this repo's primary host):
powershell -File scripts/check-frontend-isolation.ps1
powershell -File scripts/check-dep-edges.ps1
powershell -File scripts/check-standards.ps1
powershell -File scripts/security-audit.ps1
# Unix twins also exist (*.sh); e2e still bash-oriented:
bash scripts/e2e-admin.sh                   # needs dev-admin-stack.sh
bash scripts/ci.sh
```

Docs: [`docs/FRONTENDS.md`](docs/FRONTENDS.md) (five shells) · [`docs/STANDARDS.md`](docs/STANDARDS.md) (AI/human norms) · [`docs/SUPPORTED-VERSIONS.md`](docs/SUPPORTED-VERSIONS.md) · [`docs/RELEASE.md`](docs/RELEASE.md) · [`docs/UPGRADING.md`](docs/UPGRADING.md) · [`docs/`](docs/README.md) · [`AGENTS.md`](AGENTS.md) · crate map: [`crates/README.md`](crates/README.md) · deploy: [`deploy/README.md`](deploy/README.md)
