# Round-1 汇总：统一边界 vs 独立模块

**阶段**：研究完成（12/12），**尚未进入开发 / 未锁定技术栈**。  
**日期**：2026-11-26

## 1. 已审样本与分数（领域内相对分，不可跨域硬排）

### Web

| 项目 | 分 | 主贡献 |
|------|----|--------|
| Loco | 82 | Boot / AppContext / StartMode / QueueProvider |
| FastAPI | 90 | 类型驱动参数、Dependant、OpenAPI 同源 |
| Laravel | 91 | Provider 两阶段、Container、Gate |
| Django | 91 | 完整框架 + ModelAdmin 注册 + Permission |

### Admin

| 项目 | 分 | 主贡献 |
|------|----|--------|
| FastAPIAdmin | 76 | 平台：接口权限码 + 数据范围；Session 改权不自动失效（已证实） |
| Filament | 89 | 声明式 Resource/Schema，Policy 复用 |
| Refine | 85 | Data/Auth/Access Provider 契约 |
| （Django Admin） | — | 注册表 + 策略对象（见 Django 报告） |

### Agent

| 项目 | 分 | 主贡献 |
|------|----|--------|
| LangGraph | 88 | StateGraph + Checkpointer + interrupt |
| Pydantic AI | 88 | Agent[Deps,Out] + RunContext + durable 桥 |
| OpenAI Agents | 84 | 最小 Runner 循环 + Handoff + Guardrail |

### Infra

| 项目 | 分 | 主贡献 |
|------|----|--------|
| Temporal | 90 | 事件溯源持久化执行（外置平台） |
| Langfuse | 82 | Trace/Prompt/Evals 运营平台（外置） |

---

## 2. 核心命题（必须坚持）

```
Web Core            ≠  Admin UI
Web Core            ≠  Agent Runtime
Agent Runtime       ≠  Graph/Checkpoint
Graph/Checkpoint    ≠  Temporal
Agent Trace hooks   ≠  Langfuse
```

三线优秀架构 **分别吸收**；能力进底座时只统一「语义与契约」，不统一成功能大杂烩。

---

## 3. 建议能力归属（研究结论，非实现方案）

### 3.1 适合进入 Framework Core（统一）

| 能力 | 样本依据 |
|------|----------|
| Boot / 配置 / 进程角色 | Loco StartMode |
| 模块注册（register/boot 两阶段思想） | Laravel Provider |
| 请求级校验 + OpenAPI 同源 | FastAPI |
| 显式共享基础设施句柄 | Loco AppContext（可与 Provider 填充并存） |
| 中间件管道 | 四者皆有 |
| 认证 + **授权原语**（perm 码 / Policy / can(resource,action)） | Django / Laravel / Refine / FastAPIAdmin |
| 行级数据范围钩子（可选策略） | FastAPIAdmin Permission；Filament query scope |
| 事件/钩子、Cache/Storage/Job **接口** | Laravel / Loco |
| CLI / 代码生成（约定） | Loco / Laravel / Filament generators |

> ORM、HTTP 运行时：**适配器位**，Round-1 **不锁定** 具体 crate。

### 3.2 适合独立 Admin 模块

| 能力 | 样本依据 |
|------|----------|
| Resource / ModelAdmin 注册表与元数据 | Django、Filament |
| Form / Table / Action Schema（可序列化元数据） | Filament |
| 菜单/按钮与权限码联动 | FastAPIAdmin |
| 前端适配（Refine Provider 或自研 SPA） | Refine——UI 可换 |
| 平台型业务包（生成器、运维大盘等） | FastAPIAdmin——**可选应用包**，非 Core |

### 3.3 适合独立 Agent 层

| 能力 | 样本依据 |
|------|----------|
| 默认 Runner（tool loop + handoff + guardrail） | OpenAI Agents |
| 类型化 Tool / Deps / Output | Pydantic AI |
| 可选 Graph + Checkpointer + interrupt | LangGraph |
| MCP / LLM Provider 适配器 | 三者生态 |
| Instrumentation 事件发射（OTel GenAI 形状） | OA tracing、Pydantic instrument、Langfuse 摄取 |

### 3.4 明确外置 Infra（对接，不内嵌重写）

| 系统 | 角色 |
|------|------|
| Temporal | 长事务 / durable workflow |
| Langfuse（或等价 OTel 后端） | Trace、Prompt、Evals、成本 |
| 对象存储 / MQ / PG / Redis | 标准适配器 |

---

## 4. 三种「依赖」模型的组合结论

| 模型 | 样本 | Rust 研究取向 |
|------|------|----------------|
| 应用级模块注册 | Laravel Provider | trait/注册表，**编译期友好**，慎完整 IoC 运行时 |
| 请求级依赖图 | FastAPI Dependant | Extractor / 宏，OpenAPI 同源 |
| 显式 Context | Loco AppContext | 基础设施句柄结构化、可测试 |

**不要单选**；Core 应允许「Provider 填充 Context + 请求级提取器」。

---

## 5. Admin 四范式对照（实现前必读）

| 范式 | 代表 | Rust 启示 |
|------|------|-----------|
| 框架原生策略对象 | Django Admin | 注册表 + 每资源策略 |
| 声明式 Schema | Filament | 元数据驱动 UI/API |
| 无头 Provider | Refine | 后端对齐 Data/Auth/Access 契约 |
| 一体业务平台 | FastAPIAdmin | 权限双层 + 可选模块，勿整平台塞进 Core |

推荐研究目标：**后端元数据 + 权限在 Admin/Core；UI 经 Provider 契约可换**。

---

## 6. Agent 三层对照

| 层 | 代表 | 默认是否启用 |
|----|------|----------------|
| Runtime 循环 | OpenAI Runner + Pydantic 类型 | 默认需要 |
| Graph/Checkpoint | LangGraph | 可选 |
| Durable / Observability | Temporal / Langfuse | 外置对接 |

---

## 7. 明确「不复刻 / 不优先」

- 不找「一个 Rust 版 FastAPIAdmin」作为唯一目标  
- 不把 Facade、全局 settings 魔法原样搬进 Rust  
- 不自研 Temporal History/Matching 或完整 Langfuse  
- 不把 Agent 图引擎塞进 Web 中间件栈  
- Round-1 分数 **不** 等于技术选型投票（Loco 82 仍是重要 Rust 工程样本）

---

## 8. 下一阶段（仍建议先设计、后编码）

1. **架构决策记录（ADR）** — **已启动**：见 [`architecture/`](./architecture/README.md)  
   - [ADR-001](./architecture/ADR-001-subsystem-boundaries.md) 六子系统依赖禁令  
   - [ADR-002](./architecture/ADR-002-authz-and-session.md) 授权四维 + Session 失效（含 FastAPIAdmin 反例）  
   - [ADR-003](./architecture/ADR-003-kernel-object-model.md) Kernel 对象模型  
   - [KERNEL-MVP](./architecture/KERNEL-MVP-ACCEPTANCE.md) 最小闭环验收  
2. **契约草案**（文档级，ADR 之后）：Admin DataProvider 动词、Agent Trace 事件、Checkpointer trait、Web/Data Adapter 位  
3. **垂直切片原型**（可选）：仅验证契约，不做产品功能堆砌  

**门禁**：KERNEL-MVP 场景 1–10 通过前，不进入 Web/Admin/Agent 正式实现；HTTP/ORM 具体 crate 另开 ADR，Round-1 分数不作选型票。

**设计评审（2026-11-26）**：DI / Module+Lifecycle 方向 Accepted；Web/Data/Admin 实现 Deferred；立即工作为 DI 原型 A/B/C。详见 [`architecture/DESIGN-EVAL-DI-THROUGH-ADMIN.md`](./architecture/DESIGN-EVAL-DI-THROUGH-ADMIN.md)。
