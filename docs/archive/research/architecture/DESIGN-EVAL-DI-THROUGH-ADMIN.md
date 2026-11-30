# 设计评审：DI → Module/Lifecycle → Web → Data → Admin

- **状态**：Accepted as direction（方向采纳）；**实现门禁仍以 KERNEL-MVP 为准**
- **日期**：2026-11-26
- **范围**：用户提出的 DI 引擎 V1、Module+Lifecycle、Web Runtime、Data Runtime、Admin Runtime 长文设计
- **对照**：ADR-001 / ADR-002 / ADR-003 / KERNEL-MVP

## 总评

这批设计**方向正确、边界大体清晰**，与 Round-1 与既有 ADR 同向：混合 DI（静态图 + 运行时实例）、Contribution 注册、Request Scope、Query AST + Data Scope、Admin 四维授权、默认拒绝。

主要风险不是「想错了」，而是 **纸面规格已超过可证伪范围**：在 DI 原型 A/B/C 与 Module 启停闭环未编译验证前，继续展开完整 Admin/Agent 会稀释裁决力。

**裁决：冻结 DI + Module + Lifecycle 为「设计 Accepted」；Web/Data/Admin 记为「方向 Accepted、实现 Deferred」；下一步做 DI 技术验证原型，不继续扩 Admin/Agent 长文。**

---

## 一、各子系统评价

### 1. DI 引擎 V1 — 强，可进入原型

| 决策 | 评价 |
|------|------|
| TypeId + Qualifier | 采纳；多 Provider / 多库必需 |
| Definition ≠ Instance；Freeze 后不可变 | 采纳；对齐 ADR-003 |
| 显式依赖声明 + Build 期图检查 | 采纳；优于纯运行时 `resolve` 探测 |
| DynResolver（擦除）+ 对外类型化 API | 采纳；对象安全边界正确 |
| Trait bind 时注册 `Arc<Concrete> → Arc<dyn Trait>` 转换器 | 采纳；这是 Rust DI 的硬坑，必须先用原型验证 |
| Singleton 独立于请求取消；应用关闭可取消初始化 | 采纳；KERNEL-MVP 场景 6/8/9 |
| Scope 父子 Owned/Borrowed；关闭逆序 | 采纳 |
| 默认禁止无约束动态解析 | 采纳 |
| DI 不承担全部对象创建 | 采纳；防框架绑架业务 |

**暂不定死（同意原文）**

1. `ErasedInstance` / Trait Object 恢复的具体形态  
2. Singleton 用何种 Tokio 原语（OnceCell 等）— 以取消/关闭竞争测试为准  
3. `ScopeLease` 是否公开 API — 先内部机制，HTTP/流式/Job 场景验证后再升格  

**与 KERNEL-MVP 对齐的原型门禁（必须先做）**

| 原型 | 验证点 |
|------|--------|
| A | `bind` / `bind_qualified`、类型擦除与恢复、重复 Key 失败 |
| B | Singleton 单飞、Scoped 隔离、Scope 关闭、请求取消不打断 Singleton |
| C | 环依赖、Singleton→…→Scoped 传递捕获、缺失依赖 |

通过标准沿用原文：无 unsafe、无字符串反射主路径、无跨 Scope 共享 Scoped、公开 API 不暴露擦除细节。

### 2. Module + Lifecycle — 强，紧随 DI 原型之后

| 决策 | 评价 |
|------|------|
| Module ≠ 插件；V1 无 dylib | 采纳（ADR-001） |
| Module DAG ≠ DI 依赖图 | 采纳；必须写进测试说明 |
| Registrar = services + typed Contribution | 采纳；避免 module 依赖 web/admin/agent |
| Collect→…→Freeze→Initialize→Running | 采纳 |
| 启动串行 + 失败逆序回滚 + ResourceJournal | 采纳；V1 不做无依赖并行初始化 |
| Shutdown 单次执行、调用者取消不影响关闭任务 | 采纳 |
| Optional 依赖「缺失可启动 / 存在但失败仍失败」 | 采纳；表述正确 |

**注意**

- `forge-lifecycle`「不知道 Module」与「module 依赖 lifecycle」可成立，但集成测试要在上层（application/builder）完成，避免为解耦制造空壳抽象。  
- Startup 中模块 `shutdown` 与 ResourceJournal **禁止双重 close** — 原文已强调，验收必测。

### 3. Web Runtime — 方向对，文稿不完整，实现 Deferred

**采纳**

- 业务 Handler 不依赖 Axum `Request`/`State`/`Extension`  
- `forge-web` + `forge-web-*` Adapter；DI 不依赖 Web  
- `FromRequestParts` vs `FromRequest`；单 Body 消费  
- 每请求独立 Scope；错误与 cleanup 错误合并策略  
- 流式响应必须显式 Lease（与 DI ScopeLease 验证挂钩）

**缺口**

- 原文在「Inject」处中断，**未完成**：`Inject<T>` 与 Request Scope 绑定、中间件管道、错误映射、认证挂钩、OpenAPI 同源策略。  
- 在 KERNEL-MVP / DI 原型通过前，**不**新开 Web 实现 crate。

**风险**

- 「完全自研 Handler + 宏」成本高；第一版 Adapter 可内部用 Axum，**对外类型仍属 forge-web**。这不违反「业务不绑 Axum」，但要在未来 Web ADR 写清。

### 4. Data Runtime — 方向对，实现 Deferred；避免过早锁死驱动

| 决策 | 评价 |
|------|------|
| 自有契约 + Adapter；不绑死 ORM | 采纳 |
| Query AST + Raw SQL 双轨 | 采纳 |
| Dialect 独立；PG 先、MySQL 后 | 方向采纳；**具体驱动 crate 另 ADR** |
| 显式事务；不默认每请求开事务 | 采纳 |
| 无强制通用 CRUD / 无 Active Record V1 | 采纳 |
| Migration 与多实例启动解耦（生产不默认 auto-migrate） | 采纳 |
| 读写分离不自动猜 SQL | 采纳 |

**收紧**

- 文中多处直接写 SQLx — 与「不预设栈」略冲。规格应写 **Adapter 位**；选型 ADR 再钉版本/MSRV。  
- Query AST 白名单列名 / `UserQuery→SecuredQuery` 与 Admin 强相关，属 Data+Admin 联合契约，Kernel 阶段不做。

### 5. Admin Runtime — 设计质量高，**范围过大，整体 Deferred**

与 ADR-002 / Filament / FastAPIAdmin 反例高度一致，下列应视为**长期硬约束**（实现可晚，语义不能丢）：

1. Resource ≠ 表  
2. Resource / Action / Record / Field 四层授权  
3. Deny by Default  
4. Record 约束进查询（及写操作 WHERE），不只事后检查  
5. `UserQuery → Policy Pipeline → SecuredQuery`  
6. Action 一等公民；Bulk 逐条范围；Financial 等风险分级  
7. 强审计与业务同事务；Async + Outbox  
8. Metadata API；前端不绑死组件库  
9. Contribution 注册 Resource  

**V1 明确砍掉（即使将来做 Admin 第一刀）**

- 完整 ABAC 表达式引擎  
- 完整条件 Schema DSL  
- 字段级权限全链路（list/detail/update/export）一次做完 — 可先 Resource+Action+Record+Scope  
- Cursor 分页、防篡改审计链、多前端同时支持  

否则 Admin 会变成第二个未验证的框架。

---

## 二、与既有 ADR / KERNEL-MVP 的一致性

| 点 | 一致？ | 说明 |
|----|--------|------|
| Kernel 不依赖 Web/Admin/Agent | 是 | DI/Module 文均遵守 |
| Authz 四维 + Session 失效 | 是 | Admin 文强化；Session 失效仍在 Auth 契约，不单靠 Admin |
| 静态构建优先 + 运行时注册补充 | 是 | DI 文第十三节正确收束 |
| KERNEL-MVP 先于 Web/Data/Admin 编码 | **需强制** | 长文顺序易诱导「先写完 Admin 再写 Kernel」— **否决该推进顺序** |
| 不预设 HTTP/ORM | 部分 | Data/Web 已点名 Axum/SQLx — 记为候选，非锁定 |

---

## 三、架构推进顺序（修订）

```
已完成：Round-1 审查 + ADR-001/002/003 + KERNEL-MVP 规格
    │
    ▼
现在：DI 原型 A/B/C（可独立 workspace / crate，不拉 Web）
    │
    ▼
Module DAG + Lifecycle 启停/回滚（对接 DI Freeze）
    │
    ▼
KERNEL-MVP 场景 1–10 全绿
    │
    ▼
ADR：Web 契约（补全 Inject/Middleware/Error）+ Data 契约（Executor/Tx/AST）
    │
    ▼
垂直切片：一个带校验与显式事务的 HTTP 资源
    │
    ▼
ADR：Auth 存储与 Session 失效实现
    │
    ▼
Admin 最小垂直切片（Resource list/view + Record Scope + 一个 Action）
    │
    ▼
Agent Runtime 设计（可与 Admin 切片并行「只写规格」，实现仍靠后）
```

**否决**：在 DI 原型未通过前继续写完整 Agent Runtime 长文作为「下一步唯一工作」。Agent 可列**问题清单**，不展开与 DI 同量级的伪代码规格。

---

## 四、需要补全的设计缺口（短列表）

1. **Web `Inject<T>`**：与 Request Scope 绑定、禁止注入 Scoped 到后台 `spawn` 无 Lease 路径。  
2. **中间件与 Scope 创建时机**：鉴权后是否重建 Scope / 写入 Identity。  
3. **Contribution 冲突策略**：同类型多模块 contribute 是 merge 还是 fail（Web routes vs Admin resources 可能不同）。  
4. **权限版本 / Session 撤销** 与 Admin Metadata ETag 的统一（ADR-002 落点）。  
5. **Agent**：仅保留「Run/Checkpoint/Tool 幂等」问题清单，细节等 Kernel 稳后再写。

---

## 五、可写入「已确定」的决策摘要（跨文档）

1. DI = 静态依赖图 + 类型化定义 + 运行时实例管理；非全能 IoC。  
2. 服务键 = Contract TypeId + Qualifier；Freeze 后注册表不可变。  
3. Module 用 Contribution，不让 `forge-module` 依赖功能 Runtime。  
4. 启停：串行初始化、逆序回滚/关闭、异步 Shutdown、单次 Shutdown Coordinator。  
5. Web/Data/Admin/Agent 均为可选 Runtime；业务入口共享应用服务与授权原语。  
6. 查询安全：结构化 AST + 参数化 + Policy Pipeline；Raw SQL 显式授权声明。  
7. Admin：四维授权 + Deny by Default + Action/Audit/Outbox 方向；实现分阶段。  

---

## 六、下一步具体产出（执行清单）

1. 建立 DI 原型 crate（名称可暂用 `forge-di` 或 `di-spike`），实现原型 A→B→C。  
2. 将本文「暂不定死」三项写成原型实验记录（通过/失败原因）。  
3. 补一份极短的 **Web Inject 补丁笔记**（半页），闭合文稿断点；不写完整 Web ADR，直至 KERNEL-MVP 通过。  
4. **不**开启 Admin/Agent 实现仓库。  
