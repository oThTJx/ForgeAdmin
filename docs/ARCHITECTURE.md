# Architecture（一页）

Forge = **可裁剪 Kernel** + **产品 host（Forge Admin）** + **编译期插件**。

```text
┌─────────────────────────────────────────────────────────┐
│ Product: apps/forge-admin (server + web + builtin plugins) │
│ Builtin: apps/.../plugins/{system,task,storage}            │
│ Business samples: repo-root plugins/ (e.g. orders)         │
├──────────────┬──────────────┬──────────────┬────────────┤
│ forge-web    │ forge-auth   │ forge-admin-runtime │ forge-jobs │
│ forge-data   │ forge-agent  │ plugin-api          │ forge-obs  │
├──────────────┴──────────────┴─────────────────────┴────────────┤
│ Kernel: forge-kernel (core · di · lifecycle · module · config · ctx) │
├─────────────────────────────────────────────────────────┤
│ Adapters: forge-web-axum · forge-data-postgres · OTLP   │
│ examples/* = capability slices（非产品入口）              │
└─────────────────────────────────────────────────────────┘
```

**产品入口**：[`apps/forge-admin`](apps/forge-admin/README.md) — 插件组装、系统管理完备；扩展 = 新 `forge-plugin-*`，不做代码生成器主路径。  
**持久化**：产品 host 使用 Postgres（`FORGE_DATABASE_URL` 必填，启动跑**版本化迁移** `Migrator` + 幂等种子）；系统目录、用户、会话、审计、任务队列均落库。宿主内置 `JobWorker` 消费 `PgJobQueue`，定时任务存于 `forge_job_schedules`、按 UTC cron 触发、可在任务页增删改（示范 `demo.echo` 每分钟）。  
**前端**：Refine + Ant Design；菜单权威在服务端，前端只做 `componentKey` 映射。  
**禁边**：`scripts/check-dep-edges.ps1`（ADR-001）。  
**build/adopt**：见 [ADR-028](archive/research/architecture/ADR-028-build-adopt-freeze.md)。  
**路线图**：见 [ROADMAP.md](ROADMAP.md)。  
**crate 分层**：见 [../crates/README.md](../crates/README.md)。
