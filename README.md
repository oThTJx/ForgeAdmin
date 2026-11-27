# Forge Kernel（工作名）

从零设计的 Rust 通用开发底座。**不以** Loco / FastAPI / Laravel 等为代码基础；可用成熟库（tokio、serde、toml；axum 仅作 Adapter）。

## 原则

- **仓库可大而全，消费可裁剪**（[ADR-004](research/architecture/ADR-004-composable-harness.md)）
- Kernel 不依赖 Web / Admin / Agent
- 业务 Handler **不**使用 Axum extract 类型（[ADR-005](research/architecture/ADR-005-web-runtime.md)）
- 语言 / 工具链基线见 [Rust 官方文档索引](references/docs/rust-official.md)；架构样本见 [references/](references/README.md)

## Crates

| Crate | 层 | 职责 |
|-------|----|------|
| `forge-core` | Kernel | ID、取消、Authz 占位 |
| `forge-di` | Kernel | 类型化 DI / Scope |
| `forge-lifecycle` | Kernel | 启停状态机、ResourceJournal |
| `forge-module` | Kernel | 模块 DAG、Contribution、回滚 |
| `forge-config` | Kernel | TOML + 环境覆盖 + Validate |
| `forge-context` | Kernel | Execution / Request 上下文 |
| `forge-web` | Capability | 路由、Handler、Inject、Extractor |
| `forge-web-axum` | Adapter | Axum 桥接（可删） |
| `forge-data` | Capability | Executor、事务、Query AST、Migration、内存库 |
| `forge-data-postgres` | Adapter | PostgreSQL（sqlx） |
| `forge-auth` | Capability | Session、perm_version、权威 status |
| `forge-admin` | Capability | Resource / Action / Record Scope |
| `forge-agent` | Capability | Run / Tool / Checkpoint |
| `forge-jobs` | Capability | 入队 / Worker / 重试 / 取消 |
| `forge-obs` | Adapter | tracing 安装；可选 OTLP（ADR-027） |
| `forge` | Umbrella | feature 门闸 re-export（ADR-014/015） |
| `forge-cli` | Tooling | `new app` / `generate resource` |

## 黄金路径（推荐入口）

```bash
cargo run -p golden-path          # http://127.0.0.1:3010
cargo run -p forge-cli -- new app my-admin
cargo run -p forge-cli -- generate resource Order --fields title:text,qty:int,owner_id:text --out apps/my-admin
```

登录 → `/admin/notes` + `/admin/orders` CRUD（分页 `_start/_end`、排序、字段过滤）→ `/admin/access` → `/admin/audit` → `GET /openapi.json`。  
Refine 适配：[`examples/golden-path/refine-provider.ts`](examples/golden-path/refine-provider.ts)。  
仓库提供 Provider 适配样例，**不内置前端应用**；业务项目自建 Refine/React 前端。  
详情：[`examples/golden-path/README.md`](examples/golden-path/README.md)。

## 命令

```bash
cargo test --workspace
cargo run -p golden-path      # 黄金路径：Auth + Admin CRUD + Access → :3010
cargo run -p golden-path --features postgres   # Scope → SQL（需 FORGE_DATABASE_URL）
# 管理后台 UI（另开终端）：
#   cd examples/golden-path-ui && npm install && npm run dev   → :5173
cargo run -p minimal-kernel   # 仅 Kernel
cargo run -p basic-api        # Web + Data + Auth（内存）→ :3000
cargo run -p basic-api --features postgres   # 需 FORGE_DATABASE_URL
cargo run -p agent-cli        # Agent Runner（无 Web）
cargo run -p jobs-cli         # Jobs Worker（无 Web；可设 FORGE_JOBS_FILE）
cargo run -p jobs-cli --features postgres   # 需 FORGE_DATABASE_URL → PgJobQueue
cargo run -p forge-api        # 伞形 forge → :3002（CORS/限流 + ValidatedJson + OpenAPI）
powershell -File scripts/check-dep-edges.ps1   # ADR-001 依赖禁边
# 可选 Postgres 集成测：
# FORGE_DATABASE_URL=postgres://... cargo test -p forge-data-postgres -- --ignored
# FORGE_DATABASE_URL=postgres://... cargo test -p forge-admin --test pg_table_scope -- --ignored
# FORGE_DATABASE_URL=postgres://... cargo test -p forge-auth --features postgres -- --ignored
# FORGE_DATABASE_URL=postgres://... cargo test -p forge-jobs --features postgres -- --ignored
```

- `golden-path`：**time-to-first-CRUD** 验收样例（Argon2、Session TTL、多入口/`entries`、attrs 范围、Refine CRUD/Access、Audit、OpenAPI）
- `golden-path-ui`：Refine 管理后台（`examples/golden-path-ui`，对接 `:3010` → 浏览器 `:5173`）
- `minimal-kernel`：可裁剪示范（无 Web/Data/Admin/Agent/Jobs）
- `basic-api`：登录、受保护 users（**无** Admin）；默认内存，可选 `postgres`（leaf crates）
- `agent-cli`：ScriptPlanner + Tool，证明 Agent 可不依赖 Web
- `jobs-cli`：入队并 drain；**多进程生产用 Postgres**（`FORGE_DATABASE_URL` + `--features postgres`）；File 为单进程持久化（lease/自动续租/退避/死信）；内存仅演示
- `forge-api`：只依赖伞形 `forge`；含 AccessLog、CORS、SecurityHeaders、限流/超时、probes、nest 保护区（required AuthSession）、logout、`GET /openapi.json`；监听可用 `FORGE_HTTP_*`

文档：[ARCHITECTURE.md](ARCHITECTURE.md) · [ROADMAP.md](ROADMAP.md) · [STABILITY.md](STABILITY.md) · [CHANGELOG.md](CHANGELOG.md) · [research/architecture/](research/architecture/README.md)
