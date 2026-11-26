# ADR-009：Agent Runtime 最小切片

- **状态**：Accepted（切片通过）
- **日期**：2026-11-26
- **前置**：ADR-002/003/004、KERNEL-MVP、DI Scope 实测；解答 [AGENT-OPEN-QUESTIONS](./AGENT-OPEN-QUESTIONS.md)

## 开放问题裁决

| # | 裁决 |
|---|------|
| 1 Run/Turn/Step ↔ Scope | **Run** = 根 `CancelToken` + 可选 DI Scope；**Turn** = 子 token；**Step**（含 Tool）= 孙 token。父取消 → 子可见。 |
| 2 Checkpoint | 最小字段：`run_id`、`seq`、`payload: Value`。`put` 覆盖最新；本切片**不做**中间 writes 流。 |
| 3 Tool 幂等 | Tool 元数据：`idempotent: bool`；非幂等默认禁止自动重试（Runner 不重放失败 Step）。 |
| 4 HITL | 中断后从 **下一未完成 Step** 恢复；**禁止**重放已 `Completed` 的 Model Turn。 |
| 5 跨 Tool 事务 | **禁止**。Tool 内可用短事务；Run 不持有 `Transaction`。 |
| 6 流式背压 | Deferred（本切片同步事件队列 + 容量上限丢弃策略即可）。 |
| 7 Trace | 内存 `TraceSink` 事件：`RunStarted` / `StepStarted` / `StepFinished` / `ToolDenied` / `Cancelled`；外置 OTel Deferred。 |
| 8 Tool 权限 | **复用** ADR-002：Tool = Action 维（`can_invoke_tool` → permission 码）；不另起 RBAC。Record/Scope 由 Tool 实现内调 Admin/Data。 |

## 决定（本切片范围）

1. `forge-agent` Capability；`AgentContribution` 注册 Tool  
2. `ToolDefinition` + `ToolHandler`；未声明 permission → 拒绝  
3. `AgentRunner`：单轮「选 tool → 鉴权 → 执行 → checkpoint」循环（无真实 LLM；用 `ScriptPlanner` 测闭环）  
4. `MemoryCheckpointer`  
5. Kernel / `basic-api` **不**依赖本 crate  

## 不做什么

真实模型适配、MCP 协议、图引擎、持久化 DB Checkpoint、跨 Run 租赁。

## 验收

- [x] 父 Cancel → 进行中 Step 观察到取消  
- [x] 无 Tool 权限 → 拒绝且不执行副作用  
- [x] 非幂等失败 Step 不自动重试  
- [x] Checkpoint `put` 可恢复 seq / resume 不重放已完成 Step  
- [x] 不引 `forge-agent` 时可裁剪  

