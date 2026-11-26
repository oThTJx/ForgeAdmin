# ADR-003：Kernel 对象模型

- **状态**：Accepted（设计裁决；DI 存储细节待 MVP 代码验证）
- **日期**：2026-11-26
- **依据**：Loco AppContext/Hooks；Laravel Provider 两阶段；Kernel 技术规格 V1；ADR-001

## 背景

若把「配置、服务、请求用户、事务、Agent 状态」塞进单一 `AppContext`，后续 Web/Job/Agent 无法隔离生命周期。Kernel 必须先分清：**谁拥有资源、谁携带执行信息、谁负责启停**。

## 决定

### 1. 五类核心对象（职责不合并）

| 对象 | 职责 | 非职责 |
|------|------|--------|
| **Application** | 组装配置/模块/容器；驱动 build → start → run → shutdown | 不持有路由表、Session、Agent Run 状态 |
| **ModuleRegistry** | 模块元数据、依赖 DAG、拓扑序 | 不直接 new 全部业务对象 |
| **Container** | 服务**定义**与 Singleton 实例 | 不存放 Request 级对象 |
| **Scope** | 一次执行边界内的 Scoped 实例与资源关闭 | 不充当业务 DTO |
| **LifecycleManager** | 启停状态机、失败回滚、异步 Shutdown | 不负责服务注册表本身 |

`Container ≠ Scope`。`Context ≠ Scope`。

### 2. Module：声明与运行分离

模块生命周期三阶段：

| 阶段 | 允许 | 禁止 |
|------|------|------|
| **Describe** | ID、版本、依赖 | I/O、网络 |
| **Register** | 注册服务/路由声明/任务声明/扩展点 | 启动后台任务、接流量 |
| **Initialize** | 建池、健康检查、装载只读状态 | 对外接业务流量 |

原则：

- **内置模块**：编译期组合，静态类型优先。
- **依赖排序**：按 DAG 拓扑启动，逆序关闭；禁止依赖注册调用顺序。
- **失败回滚**：Initialize 失败 → 已成功模块逆序 `shutdown`；部分资源用受控 Rollback/资源句柄登记，避免「半启动 Running」。
- **模块 ≠ 插件**：不因有 Module 就实现动态库加载。

### 3. DI：静态构建优先，运行时注册补充

| 模式 | 用途 |
|------|------|
| 显式构造函数 / 应用组装 | 业务服务默认路径 |
| 类型化 `singleton` / `scoped` / `transient` 注册 | 框架模块与可替换 Provider |
| `Any` / TypeId Map | **仅**扩展槽，不作主 DI |

生命周期：

| Lifetime | 含义 |
|----------|------|
| Singleton | 每 Application 至多一实例；并发初始化单飞 |
| Scoped | 每 Scope 至多一实例；Scope 间隔离 |
| Transient | 每次解析新建；**禁止**被 Singleton 长期持有后当作短命语义 |

**硬约束（构建期检查）**：

- Singleton **不得**依赖 Scoped。
- 依赖环在 Build 失败，不提供「自动破环」。
- 服务身份 = 契约类型 + 可选 Qualifier（多 DB/多 Model Provider）；业务代码避免散落魔法字符串。

DI 内部（Registry / Resolver / Scope / LifetimeChecker）的存储与 `async` 工厂形态，以 [KERNEL-MVP](./KERNEL-MVP-ACCEPTANCE.md) 实测为准；本 ADR 锁定**语义**，不锁伪代码实现。

### 4. Context 与 Scope 分层

| 类型 | 是什么 |
|------|--------|
| **ExecutionContext** | `execution_id` / `trace_id` / `deadline` / `CancellationToken` |
| **RequestContext / JobContext / AgentRunContext** | 在 Execution 上叠加领域身份字段 |
| **Scope** | 资源与 Scoped 服务容器；可嵌套；子 Scope **不**夺取父资源所有权 |

规则：

- 业务数据走 Context；需释放的资源走 Scope。
- **不**默认用 `thread_local` 传 RequestContext（async 迁移不安全）。
- 重要依赖显式传递；隐式传播仅限 Trace/取消等基础设施，且受控。
- Agent Run / Tool Execution 使用独立 Scope 树（为阶段 4 预留），Kernel MVP 至少验证「子 Scope 关闭不释放父资源」。

### 5. 异步关闭优先于 Drop

| 机制 | 用途 |
|------|------|
| `Shutdown`（async，带 deadline） | 连接池、任务、队列的正常关闭 |
| `Drop` | 内存/同步句柄兜底；**不做**业务提交 |

关闭顺序示意：停接新流量 → 取消在途 → 等待（有超时）→ 关基础设施 → 释放剩余。超时后进入**明确**的强制终止策略（记入错误/指标），不静默挂死。

### 6. 错误分层

Kernel 对外可汇总为 `BuildError` / `ModuleError` / `ResolveError` / `LifecycleError` / `ScopeError` / `ConfigError` / `ShutdownError` 等，每类带：阶段、模块或服务标识、是否可重试、source。

- Kernel **不知道** HTTP 状态码或 LLM Provider 错误 JSON。
- Web/Agent 各自做映射。

### 7. 初期 crate 边界（命名暂定 `forge-*`，可改）

| Crate | 提供 | 不提供 |
|-------|------|--------|
| `*-core` | ID、基础错误、公共标记类型 | 容器实现 |
| `*-config` | 加载、环境覆盖、校验 | 业务配置语义 |
| `*-context` | Execution/Request/… Context | DI |
| `*-lifecycle` | 状态机、Shutdown | 服务注册 |
| `*-di` | Definition、Resolver、Scope、Lifetime检查 | 模块 DAG |
| `*-module` | Module 定义、Registry、DAG | 具体业务 |

依赖：`module → di + lifecycle`；`di`/`lifecycle` **不**反向依赖 `module`。MVP 可先单包模块化目录，**逻辑边界等同上表**，再拆 crate。

## 不做什么

1. 不做 Laravel 式字符串 Service Locator 作为主路径。
2. 不做「一个全局 HashMap\<TypeId, Any\> 解决所有 DI」。
3. 不把 Router、DB Pool、Agent State 字段写死在 Application 结构体上。
4. 不在 MVP 锁定完整 Graph Agent 或 Admin Resource Trait。

## 验收

见 [KERNEL-MVP-ACCEPTANCE.md](./KERNEL-MVP-ACCEPTANCE.md)。本 ADR 额外要求：

- [ ] 文档与代码中 Application / Container / Scope / Context 四处命名不混用。
- [ ] 生命周期违规（Singleton→Scoped）在 Build 失败并带可读链。
- [ ] 模块 Initialize 失败触发逆序 shutdown 的集成测试存在。

## 后果

- 开发者需接受显式组装与模块声明，换取可测试与可关闭。
- DI 能力弱于动态语言全能容器；复杂替换通过 Provider/Adapter 边界完成。
- Agent/Web 的 Scope 模型一旦在 MVP 测通，后续 Runtime 不得另起一套生命周期语义。
