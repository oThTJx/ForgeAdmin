# ADR-001：六子系统边界与依赖禁令

- **状态**：Accepted（设计裁决，待实现验证）
- **日期**：2026-11-26
- **依据**：Round-1 汇总；独立架构 V1；样本：Loco / Laravel / Refine / LangGraph / Temporal / Langfuse

## 背景

底座若做成「一个大 Framework」，普通 Web API 会被迫拖入 Admin/Agent；Agent 又会反向污染 HTTP 栈。Round-1 已证明三线问题域不同，必须分子系统。

## 决定

框架由六个**可组合、禁止循环依赖**的子系统构成：

| 子系统 | 职责 | 默认是否启用 |
|--------|------|--------------|
| **Kernel** | Application、Module、Lifecycle、Config、DI、Context、错误、可观测钩子 | 是 |
| **Web Runtime** | HTTP/WS、路由、中间件、Extractor、校验、响应映射、OpenAPI | 按需 |
| **Data Runtime** | 事务、查询契约、Repository 约定、Migration 契约、DB Adapter | 按需 |
| **Admin Runtime** | Resource/Schema/Action、后台入口授权、与 Data Scope 协作 | 按需 |
| **Agent Runtime** | Agent/Runner/Tool/State/Checkpoint/HITL、Model Provider 契约 | 按需 |
| **Extension** | Provider/Adapter 注册约定；受控 Plugin（后期） | 约定优先于实现 |

**Infrastructure Adapters**（PostgreSQL、Redis、S3、MQ、LLM、OTel 后端）**不属于 Kernel**，只实现各 Runtime 声明的契约。

### 依赖方向（硬规则）

```
Application
    ├── Admin Runtime ──► Web Runtime
    │                 └──► Data Runtime
    ├── Agent Runtime ──► Kernel（Context / Scope / 取消）
    │                 └──► Data / Storage 契约（非具体 DB crate）
    ├── Web Runtime ──► Kernel
    ├── Jobs（若独立）──► Kernel + Data 契约
    └── Data Runtime ──► Kernel

Kernel ──✗──► Web / Admin / Agent / 具体 Adapter
Web    ──✗──► Admin / Agent
Agent  ──✗──► Web / Admin
Data   ──✗──► Web / Admin / Agent
```

`──✗──►` = 禁止 Cargo 依赖与类型层依赖。

### 能力归属（摘要）

| 能力 | 归属 |
|------|------|
| Boot / Module / Config / DI / Scope | Kernel |
| 路由 / Middleware / Extractor | Web |
| 事务 / Query AST / Migration 契约 | Data |
| Resource / Form-Table Schema / Admin Action | Admin |
| Runner / Tool / Checkpoint / HITL | Agent |
| Temporal / Langfuse | **外置平台**，仅 Adapter 对接，不内嵌重写 |
| Authz **原语**（can / policy 响应 / scope 钩子） | Kernel 契约；规则实现可在应用或 Admin |
| Authz **后台 UI 元数据** | Admin |

## 不做什么

1. 不把 Admin CRUD 生成器塞进 Kernel。
2. 不把 Agent 图引擎或 LLM SDK 放进 Kernel / Web。
3. 不自研 Temporal History/Matching 或完整 Langfuse。
4. 不因「以后可能用到」让 Kernel 依赖具体 HTTP/ORM crate。
5. 第一版不做 Rust `dylib` 动态插件 ABI；第三方扩展优先进程外或后期 WASM。

## 验收

- [x] 依赖图文档与 Cargo workspace 一致；`scripts/check-dep-edges.ps1` 检查禁止边。
- [x] 最小示例 `basic-api` 仅依赖 Kernel + Web + Data + Auth，**不**链接 Admin/Agent。
- [x] `golden-path` 演示 Admin + 多入口 / 可扩展 attrs（ADR-010）。
- [x] 最小示例 `agent-cli` 可在无 Web 依赖下跑通 Runner 契约桩。
- [x] 禁止边由脚本强制；新增 Kernel → Web/Admin/Agent/Jobs 依赖须先改本 ADR。

## 后果

- 包会变多，初期以 **契约 crate + 少量实现** 控制数量（见 KERNEL-MVP）。
- 跨入口复用业务逻辑（HTTP / Job / Agent Tool）必须下沉到应用服务层，不能写在 Web Handler 内。
