# 审查报告：OpenAI Agents SDK（Python）

| 字段 | 值 |
|------|----|
| 路径 | `references/agent/openai-agents-python` |
| HEAD | `6afdd47` |
| 远程 | `git@github.com:openai/openai-agents-python.git` |
| 许可证 | MIT |
| 领域 | **最小核心抽象**的 Agent Runtime |
| 日期 | 2026-11-26 |

## 1. 定位

OpenAI Agents SDK 刻意保持少量概念：`Agent`、`Runner`、`Tool`、`Handoff`、`Guardrail`、`Session`、`Trace`。用循环而非通用图 DSL 驱动执行。

- **解决**：可理解的 Agent 循环；多智能体 handoff；输入/输出护栏；内置 tracing span。
- **不解决**：任意 DAG 编排（LangGraph）；强类型 deps 体系（Pydantic AI）；产品级 Trace UI（Langfuse）。
- **样本价值**：证明 Agent 框架 **可以很薄**；Runner 文档化的循环是最佳「最小运行时」教材。仓库后期也膨胀了 sandbox/voice 等——审查时要区分 **核心 vs 扩展**。

## 2. 模块边界（证据）

```
src/agents/
  agent.py          # Agent 定义
  run.py            # Runner / AgentRunner
  run_internal/     # run_loop, guardrails, tool_execution, …
  tool.py / guardrail.py / handoffs/
  memory/ tracing/ mcp/
  sandbox/ voice/   # 扩展能力面（非最小核心）
```

核心路径：`Runner.run` → `run_internal/run_loop` → 模型调用 / tool / handoff / guardrail。

## 3. 核心调用链

### 3.1 Runner 循环（公开契约）

```280:312:references/agent/openai-agents-python/src/agents/run.py
class Runner:
    async def run(cls, starting_agent, input, *, context=None, max_turns=...,
                  hooks=None, run_config=None, session=None, ...) -> RunResult:
        """
        1. Invoke agent with input
        2. If final output (agent.output_type) → stop
        3. If handoff → loop with new agent
        4. Else run tool calls → loop
        Exceptions: MaxTurnsExceeded; Input/OutputGuardrailTripwireTriggered
        Note: Only the first agent's input guardrails are run.
        """
```

这是 **可抄进任何语言** 的状态机草图；复杂度藏在 `run_internal/`。

### 3.2 Agent

`agent.py`：聚合 tools、handoffs、instructions、output_type、input/output guardrails、hooks。可作为 tool 嵌套（agent-as-tool）。强调 **配置对象 + Runner 执行** 分离。

### 3.3 Guardrails

`run_internal/guardrails.py`：input/output 护栏并行/队列执行；触发 tripwire 异常。Tracing 有 `GuardrailSpanData`——护栏是一等可观测事件。

### 3.4 Handoff

多智能体：当前 Agent 产出 handoff → Runner 切换 `starting_agent` 继续循环（见 `run` 文档步骤 3）。Tracing 有 `handoff_span`。

### 3.5 Session / Trace

- `memory.Session`：对话持久化钩子  
- `tracing/`：span 类型覆盖 agent/generation/handoff/guardrail——**内置结构化追踪**，可导出到外部系统  

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| Tool / FunctionTool | 工具 |
| Handoff | 多智能体路由 |
| Input/Output Guardrail | 安全与合规闸 |
| RunHooks / AgentHooks | 生命周期 |
| Session | 记忆后端 |
| MCP | 外部工具协议 |
| RunConfig | 重试、碰撞策略、tracing 开关 |
| Sandbox / Voice | 扩展产品面 |

## 5. 测试与工程

- `tests/` + `integration_tests/`  
- 核心循环有详尽错误处理与 redaction（`run.py` 导入大量 `_data_redacted_*`）——生产意识强  
- 代码体量大：审查时务必盯住 `Runner` 文档循环，避免被 sandbox 淹没

## 6. 维度评分（最小 Agent Runtime）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 17/20 | 核心抽象少而硬；仓库扩展面变宽 |
| 核心实现 | 17/20 | Runner 循环清晰；internal 复杂但可跟 |
| 测试质量 | 13/15 | 单测+集成 |
| 安全性 | 14/15 | Guardrail + 错误脱敏 |
| 扩展能力 | 8/10 | Tool/Handoff/MCP/Hooks |
| 工程质量 | 8/10 | 工程完整；包体积膨胀需警惕 |
| 文档质量 | 4/5 | Runner docstring 即规范 |
| 可维护性 | 3/5 | `run_internal` 与 sandbox 增加认知负担 |
| **合计** | **84/100** | |

## 7. 对 Rust 底座的启示

**值得吸收**

1. **公开 4 步 Runner 循环** 作为默认 Agent Runtime（无图时）  
2. **Handoff** 作为多智能体原语（比过早上图简单）  
3. **Guardrail 一等公民** + 与 Trace 同源事件  
4. Agent 配置与 Runner 执行分离  
5. Session 接口外置  

**与另两者**

| | OpenAI Agents | Pydantic AI | LangGraph |
|--|---------------|-------------|-----------|
| 控制流 | while + handoff | typed agent loop（内含图） | 显式 StateGraph |
| 类型 DI | context 泛型偏弱 | **强** Deps/Output | State schema |
| 持久化 | Session | durable_exec 桥 | **Checkpointer** |
| HITL | approvals / interruptions | tool_call_approved | **interrupt()** |

Rust：**默认 Runner（OpenAI 风格）+ 类型化 Tool/Deps（Pydantic AI）+ 可选 Graph/Checkpoint（LangGraph）** 三层，而不是一个大一统 DSL。

## 8. 待深入

- [ ] `run_loop.py` 单 turn 与 stream 差异  
- [ ] Tool approval / interruption 恢复  
- [ ] Tracing processor 导出到 OTel/Langfuse 的形状
