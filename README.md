# Forge

Rust 通用开发底座（Kernel）+ **开箱中后台产品** [Forge Admin](apps/forge-admin)。

原则：仓库可大而全、消费可裁剪（[ADR-004](research/architecture/ADR-004-composable-harness.md)）；业务扩展走**编译期插件**，不做代码生成器产品路径。

## 产品入口（推荐）

**一键全栈（Docker）**：`cp .env.example .env`，设置 `FORGE_ADMIN_PASSWORD` / `POSTGRES_PASSWORD` / `REDIS_PASSWORD` / `FORGE_METRICS_TOKEN`，再 `docker compose up -d --build` → Web http://127.0.0.1:5180，API :3020。

或本地开发：

```bash
docker compose up -d postgres            # 仅起 Postgres（:5432）
export FORGE_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5432/forge
cargo run -p forge-admin-server          # API → http://127.0.0.1:3020
cd apps/forge-admin/web && npm install && npm run dev   # UI → :5180
```

浏览器打开 **http://127.0.0.1:5180**（`:5173` 是旧 golden-path-ui 演示，不是产品）。  
登录：用户名 `admin`，密码为启动时设置的 `FORGE_ADMIN_PASSWORD`（必填，拒绝弱口令），入口 `admin`。  

说明与「如何写插件」见 [`apps/forge-admin/README.md`](apps/forge-admin/README.md)。

## 插件形态

| Crate | 说明 |
|-------|------|
| `forge-plugin-api` | `AdminPluginBag` 合并契约（多插件同一 TypeId） |
| `forge-plugin-system` | 系统管理（必选） |
| `forge-plugin-task` / `storage` / `orders` | 可选 / 示范业务 |

新项目：新建 host → 依赖需要的 `forge-plugin-*` → 自写业务插件挂同一契约。

## Kernel crates

| Crate | 层 | 职责 |
|-------|----|------|
| `forge-core` … `forge-context` | Kernel | DI / Module / Lifecycle / Config / Context |
| `forge-web` / `forge-web-axum` | Capability / Adapter | 路由、Inject、Axum 桥 |
| `forge-data` / `forge-data-postgres` | Capability / Adapter | 数据访问 |
| `forge-auth` | Capability | Session、`perm_version` |
| `forge-admin` | Capability | Resource / Scope / Audit mount |
| `forge-jobs` / `forge-agent` / `forge-obs` | Capability | 任务 / Agent / 可观测 |
| `forge` | Umbrella | feature 门闸 re-export |
| `forge-cli` | Tooling | 工程脚手架（非产品扩展主路径） |

## examples（能力切片，非产品）

```bash
cargo run -p golden-path          # Auth + CRUD 切片 → :3010
cd examples/golden-path-ui && npm run dev   # 轻量 Refine 对照
```

正式中后台请用 **apps/forge-admin**，避免与 examples 双入口混淆。

## 常用命令

```bash
cargo test --workspace
cargo run -p forge-admin-server
powershell -File scripts/check-dep-edges.ps1
```

文档：[ARCHITECTURE.md](ARCHITECTURE.md) · [apps/forge-admin/README.md](apps/forge-admin/README.md) · [research/architecture/](research/architecture/README.md)
