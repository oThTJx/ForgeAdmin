# Architecture（一页）

Forge = **可裁剪 Kernel** + **产品 host（Forge Admin）** + **编译期插件**。

```text
┌─────────────────────────────────────────────────────────┐
│ Product: apps/forge-admin (server host + Refine web)    │
│ Plugins: forge-plugin-{system,task,storage,orders}      │
├──────────────┬──────────────┬──────────────┬────────────┤
│ forge-web    │ forge-auth   │ forge-admin  │ forge-jobs │
│ forge-data   │ forge-agent  │ plugin-api   │ forge-obs  │
├──────────────┴──────────────┴──────────────┴────────────┤
│ Kernel: core · di · lifecycle · module · config · ctx   │
├─────────────────────────────────────────────────────────┤
│ Adapters: forge-web-axum · forge-data-postgres · OTLP   │
│ examples/* = capability slices（非产品入口）              │
└─────────────────────────────────────────────────────────┘
```

**产品入口**：[`apps/forge-admin`](apps/forge-admin/README.md) — 插件组装、系统管理完备；扩展 = 新 `forge-plugin-*`，不做代码生成器主路径。  
**持久化**：产品默认内存可跑；生产建议 Postgres（`--features postgres` + `FORGE_DATABASE_URL`）。  
**前端**：Refine + Ant Design；菜单权威在服务端，前端只做 `componentKey` 映射。  
**禁边**：`scripts/check-dep-edges.ps1`（ADR-001）。  
**build/adopt**：见 [ADR-028](research/architecture/ADR-028-build-adopt-freeze.md)。  
**路线图**：见 [ROADMAP.md](ROADMAP.md)。
