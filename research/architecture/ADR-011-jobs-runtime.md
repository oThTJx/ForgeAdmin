# ADR-011：Jobs Runtime 最小切片

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-001/003/004、KERNEL-MVP；`forge-context::JobContext` 占位

## 背景

ADR-001 依赖图将 Jobs 列为与 Web / Agent 并列的执行入口：后台任务复用 Kernel Scope / 取消语义与 Data 契约，但**不得**拖入 HTTP 或 Admin。本切片只证明「入队 → 执行 → 重试/取消」闭环，不内嵌 Temporal。

## 决定

1. **`forge-jobs`** Capability；经 `JobContribution` 注册，`forge-module` 不命名 Job 类型。  
2. **`JobDefinition`**：`name`、可选 `permission`（复用 ADR-002 Action 维；未声明则跳过鉴权钩子）、`max_attempts`、`retryable`。  
3. **`JobHandler`**：`async` 执行；入参为 `JobInvokeContext`（含 `JobContext` + payload）。  
4. **每任务**独立 `ExecutionContext` / `Cancellation` 子树；Worker 关闭时 `cancel` 进行中任务。  
5. **队列** `JobQueue` trait + `MemoryJobQueue`（默认）/ `FileJobQueue`（ADR-017）+ `JobWorker`：`enqueue` → `drain`/`run_once`；失败且 `retryable` 且未超 `max_attempts` 则再入队（`attempt++`）。  
6. **禁止** Job 持有跨任务 / 跨重试的 Data `Transaction`（与 Agent Tool 同规）。  
7. Kernel / `basic-api` / `agent-cli` **不**依赖本 crate。

## 不做什么

- Temporal / 持久化 Outbox / 分布式锁  
- Cron 调度 DSL、延迟队列优先级堆的完备实现  
- 与 Web 请求同 Scope 的「BackgroundTasks」糖衣  

长事务与工作流外置 Temporal（见 Round-1 `temporal.md`）。

## 验收

- [x] 入队后 `run_once` 执行 Handler 且 attempt 从 1 起  
- [x] 可重试失败会再次入队直至 `max_attempts`；不可重试立即 `Failed`  
- [x] Worker/根 Cancel → 进行中 Job 观察到取消  
- [x] 无 permission → 拒绝且不执行副作用  
- [x] Cargo：`forge-jobs` 无 Web/Admin/Agent；`scripts/check-dep-edges.ps1` 通过  
