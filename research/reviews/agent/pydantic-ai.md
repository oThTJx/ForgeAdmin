# 审查报告：Pydantic AI

| 字段 | 值 |
|------|----|
| 路径 | `references/agent/pydantic-ai` |
| HEAD | `5b87089` |
| 远程 | `git@github.com:pydantic/pydantic-ai.git` |
| 许可证 | MIT |
| 领域 | **类型安全** Agent + Tool + DI +（可选）Durable Exec |
| 日期 | 2026-11-26 |

## 1. 定位

Pydantic AI 用泛型把 Agent 写成 `Agent[DepsT, OutputT]`：依赖注入、工具、结构化输出、校验都挂在类型与 `RunContext` 上。

- **解决**：强类型 Agent DX；Tool/MCP；output 校验重试；与 Temporal/Prefect/DBOS 的 durable 桥。
- **不解决**：通用图编排 DSL（有 `pydantic_graph` 但主叙事是 Agent）；完整可观测产品（可接 instrumentation）。
- **样本价值**：对 Rust **最直接**——「类型系统 + DI + Tool」三位一体；比动态 while-loop 更贴近 Rust 表达。

## 2. 模块边界（证据）

```
pydantic_ai_slim/pydantic_ai/   # 核心 Agent 运行时
pydantic_evals/                 # 评估
pydantic_graph/                 # 图（配套）
durable_exec/                   # temporal / prefect / dbos 适配
toolsets/ models/ mcp/ …
```

`Agent` 在 `agent/__init__.py`；运行态上下文在 `_run_context.py`；图节点在 `_agent_graph.py`——内部也用图，但对用户主 API 是 Agent。

## 3. 核心调用链

### 3.1 Agent 泛型定义

```542:560:references/agent/pydantic-ai/pydantic_ai_slim/pydantic_ai/agent/__init__.py
class Agent(AbstractAgent[AgentDepsT, OutputDataT]):
    """Agents are generic in dependency type AgentDepsT and output OutputDataT.
    By default Agent[object, str].
    """
```

构造参数含 `output_type`、`deps_type`、instructions、toolsets、retries、instrumentation 等（640+ 行文档化 `__init__`）。`deps_type` **主要为类型检查器存在**——运行时注入具体 `deps` 实例。

### 3.2 `RunContext`：工具侧 DI 表面

```244:323:references/agent/pydantic-ai/pydantic_ai_slim/pydantic_ai/_run_context.py
class RunContext(Generic[RunContextAgentDepsT]):
    deps: RunContextAgentDepsT
    model / usage / usage_limits / deadline
    messages / prompt / tracer
    tool_call_id / tool_name / retry / max_retries
    tool_call_approved / run_id …
```

工具函数签名取 `RunContext[Deps]` → 同时获得 **业务依赖** 与 **运行元数据**（重试、批准、预算）。这是 FastAPI `Depends` 思想在 Agent 域的对应物。

### 3.3 Toolset

`toolsets/function.py`：`@tool` 注册；可 prepare/validate；与 MCP toolset 并列。输出经 Pydantic `OutputSchema` 校验，失败可触发模型侧重试（`_max_output_retries`）。

### 3.4 Durable execution（桥接，非自研引擎）

`durable_exec/temporal/`、`prefect/`、`dbos/`：把 Agent run 挂到外部持久化工作流——**明确承认**「长跑持久化」应复用 Temporal 类系统，而不是在 Agent 库内重造。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| `deps_type` + `RunContext.deps` | 类型化 DI |
| FunctionToolset / MCP | 工具源 |
| `output_type` + validators | 结构化输出 |
| Instrumentation / tracer | 可观测挂钩 |
| durable_exec 适配器 | 持久执行 |
| `pydantic_evals` | 评估套件 |
| `pydantic_graph` | 需要图时升级 |

## 5. 测试与工程

- `tests/` 体量大（MCP、UI roundtrip、toolset…）  
- slim 包控制依赖面  
- 与 Temporal 集成说明「边界正确」

## 6. 维度评分（类型安全 Agent DX）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 18/20 | Agent/RunContext/Toolset/Durable 边界清楚 |
| 核心实现 | 17/20 | 校验重试、deadline、approval 字段齐全 |
| 测试质量 | 14/15 | 测试覆盖工具与 MCP |
| 安全性 | 12/15 | tool approval、timeout；沙箱非核心 |
| 扩展能力 | 9/10 | toolset/MCP/durable 插件化 |
| 工程质量 | 9/10 | slim + 分包 |
| 文档质量 | 5/5 | 文档与类型提示强 |
| 可维护性 | 4/5 | Agent 文件巨大，但概念稳定 |
| **合计** | **88/100** | |

## 7. 对 Rust 底座的启示

**值得吸收**

1. `Agent<Deps, Output>` 式 **泛型 Agent**  
2. `RunContext` 同时携带 deps 与 run 元数据  
3. Tool 参数/输出用类型校验；失败可重试策略显式化  
4. **Durable 外置**（对接 Temporal），Agent 库保持可测  
5. Evals 独立 crate（`pydantic_evals`）——评估不是 Runtime 的附属注释  

**与 LangGraph**：Pydantic AI 擅长「一个 Agent 的类型化循环」；LangGraph 擅长「多节点状态图」。Rust 底座两者都可能需要，但是 **两个模块**。

## 8. 待深入

- [ ] `_agent_graph` 内部节点如何映射用户可见 run  
- [ ] Deferred tool approval 完整协议  
- [ ] MCP toolset 与 app-only tools 隐藏策略
