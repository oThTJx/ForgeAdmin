---
audience: developer
status: active
title: Forge
---

# Forge

Rust + Postgres 的类型化中后台底座：契约单源、编译期裁剪、fail-closed、单二进制。

产品面是可裁剪的 **Forge Admin**（Module / Bundle / Profile 是实现词汇，不是对外第一句话）。

## 文档入口

| 我要… | 从这里开始 |
|-------|------------|
| 第一次启动产品 | [快速开始](docs/GETTING-STARTED.md) |
| 查看环境变量、Profile、Feature | [配置参考](docs/CONFIGURATION.md) |
| 使用后台、任务、文件、消息与 AI 页面 | [用户指南](docs/USER-GUIDE.md) |
| 启用或治理 AI 助手、MCP、Agent Runs | [AI 平台指南](docs/AI-PLATFORM.md) |
| 修改代码或新增 Module | [贡献指南](CONTRIBUTING.md) · [AI 协作指南](docs/AI-COLLABORATION.md) · [开发规范](docs/STANDARDS.md) |
| 跑测试、补证据、发布 | [测试指南](docs/TESTING.md) · [发布清单](docs/RELEASE.md) |
| 排查启动或运行问题 | [故障排查](docs/TROUBLESHOOTING.md) |

```text
apps/
  forge-admin/             ← Admin profile（API + 单一 web + profile.toml）
  api-minimal/             ← minimal API profile（目录 + profile.toml）
  worker/                  ← jobs-only profile（目录 + profile.toml）
bundles/                   ← TOML bundles only
crates/
  kernel/                  ← Module / Contribution / Seam
  compose/                 ← forge-compose（resolve + preflight）
  contracts/               ← forge-contracts
  runtime/                 ← web/data/auth/admin-runtime/jobs/…
  adapters/                ← axum, postgres
  modules/                 ← first-class modules under <kind>/ (see modules.toml)
  testing/                 ← testkit / harness support
  umbrella/forge           ← feature-gated re-exports
  tools/forge-cli          ← check/doctor/schema/migrate + optional `new app`
examples/                  ← capability slices（不是产品）
deploy/                    ← compose + API Dockerfile + Jenkins
docs/                      ← architecture / upgrading / security / roadmap
scripts/                   ← CI and smoke gates
```

## Product (recommended)

```bash
cp .env.example .env          # set every required secret (list: docs/GETTING-STARTED.md)
docker compose up -d --build  # → UI :5180, API :3020
```

Local:

```bash
docker compose up -d postgres
export FORGE_DATABASE_URL=postgres://postgres:$POSTGRES_PASSWORD@127.0.0.1:5432/forge
export FORGE_ADMIN_PASSWORD='your-strong-pass1'
cargo run -p forge-admin-server
pnpm install
pnpm dev                # Ant Design Pro :5180
# or one-shot: PG(55432) + API(3020) + web(:5180)
PG_BIN=/d/software/PostgreSQL/bin bash scripts/dev-admin-stack.sh
```

Shell examples use bash/Git Bash. For PowerShell equivalents (the primary
Windows host), use [`docs/GETTING-STARTED.md`](docs/GETTING-STARTED.md).

Login: username `admin`, password = `FORGE_ADMIN_PASSWORD`. Entry `admin`.

### Optional host features

Default binary links **crm + member + payment + AI gateway + commerce
(distribution / mall / CMS) + health + worker**. Profile TOML may carry
`[ai]` / `[assistant.*]` / `[agent.runs]` **policy text**, but routes and DI
only activate when you **both** compile the matching Cargo feature **and**
enable the Module (or policy) in the Profile:

```bash
# Operator/customer assistant + KB (needs OPENAI_API_KEY / provider env)
cargo run -p forge-admin-server --features module-assistant -- \
  --profile apps/forge-admin/profile.assistant.toml

# Durable agent runs (+ optional case-analysis tracer)
cargo run -p forge-admin-server --features agent-run,module-case-analysis

# Commerce ships in the default Admin profile (bundles/commerce.bundle.toml).
# Other profiles add both the Cargo feature and a Bundle row, e.g.:
cargo run -p forge-admin-server --no-default-features --features module-mall
```

Authoritative module ↔ feature map: root [`modules.toml`](modules.toml).

### Object storage

- Local filesystem is the default backend (`FORGE_STORAGE_LOCAL_ROOT`,
  default `./data/files`).
- Local and S3/OSS-compatible providers are configured in
  Admin → File storage. S3 selection requires no Cargo rebuild.
- Uploads use an owner-bound, expiring intent followed by
  `POST /admin/files/{intent_id}/complete`. Delivery is negotiated per backend:
  API proxy (server streams bytes) or direct-to-object-store (`UploadDelivery::Direct`).
  Completion re-checks the owner, size, and content type, and rejects
  size/hash mismatches. See [`docs/UPGRADING.md`](docs/UPGRADING.md) and
  [`docs/security/THREAT-MODEL.md`](docs/security/THREAT-MODEL.md).

Details: [`apps/forge-admin/README.md`](apps/forge-admin/README.md).

## Other profiles & examples

同一二进制按 profile / role 裁剪：

```bash
cargo run -p forge-admin-server --bin forge-admin -- --profile apps/api-minimal/profile.toml --role api
cargo run -p forge-admin-server --bin forge-admin -- --profile apps/worker/profile.toml --role worker
cargo run -p golden-path                 # Auth + AdminRuntime HTTP slice → :3010
cargo run -p forge-api                   # umbrella crate consumer proof
cargo run -p admin-agent                 # Admin list + Agent run-state
powershell -File scripts/smoke-examples.ps1
powershell -File scripts/smoke-admin-platform.ps1
```

Product UI: 单一 Ant Design Pro SPA at `apps/forge-admin/web` (`:5180`) — see [`docs/FRONTENDS.md`](docs/FRONTENDS.md).

## Layout rules

| Put here | Do not put here |
|----------|-----------------|
| New runtime capability → `crates/runtime/` | Business modules in `runtime/` |
| New DB/HTTP driver → `crates/adapters/` | Second Admin SPA under `examples/` |
| Module → `crates/modules/<kind>/forge-module-*` (id `forge.module.*`) | `Extension*` / `plugins/` / `capabilities/` / `extensions/` |
| Profile host → `apps/<name>/` + `profile.toml` | God Assembler host / second request DI graph |
| Product frontend → `apps/forge-admin/web` | Root `packages/` / multi-shell `web-*` |
| Deployables → `apps/` + `deploy/` | Deploy config scattered at repo root only |

## Commands

```bash
cargo test --workspace
cargo run -p forge-admin-server
pnpm lint && pnpm typecheck && pnpm test && pnpm build
# Windows (preferred on this repo's primary host):
powershell -File scripts/check-frontend-isolation.ps1
powershell -File scripts/check-dep-edges.ps1
powershell -File scripts/check-standards.ps1
powershell -File scripts/security-audit.ps1
node scripts/check-docs-links.mjs
# Unix twins also exist (*.sh); e2e still bash-oriented:
bash scripts/e2e-admin.sh                   # needs dev-admin-stack.sh
bash scripts/ci.sh
```
