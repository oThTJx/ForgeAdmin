# ADR-029：Agent = 入口 + Tool（克制）

- **状态**：Accepted
- **日期**：2026-11-27
- **前置**：ADR-001 / ADR-009 / ADR-002

## 决定

1. Agent 是**执行入口**，不是第二个权限系统：`ToolDefinition.permission` 使用与 Admin/Jobs 相同的 permission 字符串与 `permissions_grant`。
2. `AgentPrincipal` 携带 `Identity`（含可选 `entry` / `attrs`），便于与多入口策略对齐；Tool 授权仍以 permission 为主。
3. Trace 事件经 `TraceSink`；产品级 Trace UI = 外置 Langfuse / OTel（见 ADR-027）。`MemoryTrace` 仅测试/演示。
4. LLM / Planner：ScriptPlanner 演示编排；生产 LLM 用成熟 SDK 或进程外 sidecar，**不**扩通用 Planner 框架。

## 不做什么

- 不内嵌 LangGraph / 自研 DAG 引擎商品化
- 不让 Agent 绕过 Data Scope 直接拼 SQL（Tool 内应走 Data/Admin 契约）
