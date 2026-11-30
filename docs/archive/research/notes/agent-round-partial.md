# Agent 线阶段性对照（Round-1：8–10）

**状态**：研究笔记，非技术选型。  
**已审**：LangGraph、Pydantic AI、OpenAI Agents SDK。  
**尚未审（Round-1 余项）**：Temporal、Langfuse——二者是配套基础设施，**不能**当作 Agent Framework 替代品。

## 三分定位

| 样本 | 一句话 | 分 |
|------|--------|----|
| LangGraph | 有状态图 + Checkpointer + Interrupt | 88 |
| Pydantic AI | 类型化 Agent/Deps/Tool + durable 桥 | 88 |
| OpenAI Agents | 最小 Runner 循环 + Handoff + Guardrail | 84 |

## 统一 vs 独立

| 能力 | 倾向 | 依据 |
|------|------|------|
| LLM Provider 抽象 | Agent 层独立模块 | 三者都有，不进 Web Core |
| 默认 Agent 循环（tool loop） | Agent Runtime 模块 | OpenAI Runner |
| 类型化 Tool + Deps | Agent Runtime 模块 | Pydantic AI |
| 图编排 + Checkpoint | **独立** agent-graph 模块 | LangGraph；可选依赖 |
| HITL / interrupt | Runtime 原语；图模式更强 | LangGraph interrupt；OA approvals |
| Guardrail | Runtime 一等 | OpenAI；可挂策略 |
| Durable 长事务 | **Infra：Temporal** | Pydantic AI 已外置 |
| Trace/Evals 产品 | **Infra：Langfuse**（+ OTel） | 与 Runtime 事件挂钩，不替代 |
| MCP | Agent 适配器 | 三者/生态均有 |

## 架构命题（研究结论草稿）

```
Web Core          ≠  Agent Runtime
Agent Runtime     ≠  Graph Orchestrator
Graph Orchestrator ≠  Temporal
Agent Trace hooks ≠  Langfuse product
```

Rust 底座建议研究目标形态（仍非定稿）：

1. **agent-runtime**：Runner + Tool + typed context + guardrail hooks  
2. **agent-graph**（可选）：StateGraph + checkpointer trait  
3. **adapters**：MCP、LLM providers  
4. **infra 边界**：Temporal / Langfuse / OTel 为外部系统

## 下一研究

Temporal → Langfuse（Round-1 收官），然后出三线汇总「统一边界」报告。
