# Architecture（一页）

Forge 是 **可裁剪的快速开发底座**：Kernel 不依赖 Capability；业务通过 Module / feature 组合。

```text
┌─────────────────────────────────────────────────────────┐
│ Apps / examples (golden-path, basic-api, jobs-cli, …)   │
├──────────────┬──────────────┬──────────────┬────────────┤
│ forge-web    │ forge-auth   │ forge-admin  │ forge-jobs │
│ forge-data   │ forge-agent  │              │ forge-obs  │
├──────────────┴──────────────┴──────────────┴────────────┤
│ Kernel: core · di · lifecycle · module · config · ctx   │
├─────────────────────────────────────────────────────────┤
│ Adapters: forge-web-axum · forge-data-postgres · OTLP   │
└─────────────────────────────────────────────────────────┘
```

**黄金路径**：登录 → Refine CRUD → Scope/字段权限 → Access → Audit → OpenAPI。  
**生产持久化建议**：Postgres（`--features postgres` + `FORGE_DATABASE_URL`）用于 Data / Auth session / Jobs 队列 / Audit；默认构建使用内存/文件适配器。  
**前端 Admin**：Refine，不自研 SPA；演示 UI 见 `examples/golden-path-ui`（`npm run dev` → :5173）。  
**禁边**：`scripts/check-dep-edges.ps1`（ADR-001）。  
**build/adopt**：见 [ADR-028](research/architecture/ADR-028-build-adopt-freeze.md)。  
**路线图**：见 [ROADMAP.md](ROADMAP.md)。
