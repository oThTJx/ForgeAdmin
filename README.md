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
| `forge-data` | Capability | Executor、事务、Query AST、内存库 |
| `forge-auth` | Capability | Session、perm_version、权威 status |
| `forge-admin` | Capability | Resource / Action / Record Scope |
| `forge-agent` | Capability | Run / Tool / Checkpoint |

## 命令

```bash
cargo test --workspace
cargo run -p minimal-kernel   # 仅 Kernel
cargo run -p basic-api        # Web + Data + Auth → :3000
cargo run -p admin-api        # Auth + Admin 多租户/多入口 → :3001
```

- `minimal-kernel`：可裁剪示范（无 Web/Data/Admin）
- `basic-api`：登录、受保护 users（**无** Admin）
- `admin-api`：多入口登录 + 应用自定义 attrs 做数据范围（演示用 `site`，非框架内置租户）

架构文档：[`research/architecture/`](research/architecture/README.md)。
