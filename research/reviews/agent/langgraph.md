# 审查报告：LangGraph

| 字段 | 值 |
|------|----|
| 路径 | `references/agent/langgraph` |
| HEAD | `3e3dbd4` |
| 远程 | `git@github.com:langchain-ai/langgraph.git` |
| 许可证 | MIT |
| 领域 | Agent **编排 / 有状态图执行**（非单纯 LLM SDK） |
| 日期 | 2026-11-26 |

## 1. 定位

LangGraph 把 Agent/工作流建成 **共享状态图**：节点读写 State，边控制转移，Checkpointer 持久化，Interrupt 支持人机回环与恢复。

- **解决**：可暂停、可恢复、可回放的图执行；短时记忆（checkpoint）与 Store。
- **不解决**：完整 LLM Provider 生态本身（常叠 LangChain）；可观测产品台（Langfuse）；通用长事务引擎（Temporal）。
- **样本价值**：Agent 线「状态机 + 持久化」金标准；与 OpenAI Agents 的 while-loop Runner **正交**。

## 2. 模块边界（证据）

```
libs/
  langgraph/     # StateGraph, Pregel 运行时, channels, stream
  checkpoint/    # BaseCheckpointSaver + memory
  checkpoint-postgres / checkpoint-sqlite
  prebuilt/      # 高层 Agent 预置
  sdk-py / sdk-js
```

依赖方向：`StateGraph`（builder）→ `compile(checkpointer=…)` → `CompiledStateGraph`/`Pregel` 执行；持久化经独立 checkpoint 包。

## 3. 核心调用链

### 3.1 构图：`StateGraph`

```132:146:references/agent/langgraph/libs/langgraph/langgraph/graph/state.py
class StateGraph(Generic[StateT, ContextT, InputT, OutputT]):
    """A graph whose nodes communicate by reading and writing to a shared state.
    The signature of each node is `State -> Partial<State>`.
    ...
    StateGraph is a builder class ... must first call `.compile()`
    """
```

状态键可带 **reducer**（多节点写同一键时聚合）。`context_schema` 暴露不可变运行上下文（user_id、连接等）。

### 3.2 编译：挂 Checkpointer / Interrupt 点

```1178:1215:references/agent/langgraph/libs/langgraph/langgraph/graph/state.py
def compile(self, checkpointer: Checkpointer = None, *, store=None,
            interrupt_before=None, interrupt_after=None, ...):
    # checkpointer = versioned short-term memory; requires thread_id in config
```

### 3.3 持久化契约：`BaseCheckpointSaver`

```199:215:references/agent/langgraph/libs/checkpoint/langgraph/checkpoint/base/__init__.py
class BaseCheckpointSaver(Generic[V]):
    # get_tuple / list / put — thread_id 为主键
    # 无 checkpointer 则无法 resume / time-travel
```

实现分包：memory / postgres / sqlite + conformance 测试包——**适配器质量信号强**。

### 3.4 HITL：`interrupt()`

```983:1005:references/agent/langgraph/libs/langgraph/langgraph/types.py
def interrupt(value: Any, *, response_schema=None) -> Any:
    """Pause with GraphInterrupt; resume via Command; requires checkpointer.
    Node re-executes from start on resume; multiple interrupts matched by order.
    """
```

执行模型：**中断 → 持久化 → 客户端 Command 恢复 → 节点重入**。不是「卡在 await 中间」，而是显式可恢复语义。

### 3.5 运行时内核：Pregel

`pregel/`：调度、读写 channel、重试、checkpoint 写入、流式事件。图编译后落到 Pregel，而非简单递归。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| `add_node` / `add_edge` / 条件边 | 构图 |
| Channels + reducers | 状态合并语义 |
| Checkpointer 实现 | 存储后端 |
| Store | 跨 thread 长期记忆 |
| `interrupt_before/after` | 声明式断点 |
| Stream transformers | 事件形态 |
| prebuilt | 开箱 Agent 图 |

## 5. 测试与工程

- `checkpoint-conformance` 强制后端行为一致  
- 大量 interrupt/stream 测试（sdk-py）  
- Monorepo 分包清晰

## 6. 维度评分（Agent 编排领域）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 19/20 | Builder/Compile/Pregel/Checkpoint 分层清楚 |
| 核心实现 | 18/20 | interrupt+checkpoint 语义完整 |
| 测试质量 | 14/15 | conformance + 中断用例 |
| 安全性 | 11/15 | 偏执行安全；鉴权不在本层 |
| 扩展能力 | 9/10 | checkpointer/store/channel 可插拔 |
| 工程质量 | 9/10 | 分包与版本演进（deprecated 注释多） |
| 文档质量 | 4/5 | 文档与版本说明密 |
| 可维护性 | 4/5 | Pregel 复杂，但边界可读 |
| **合计** | **88/100** | |

## 7. 对 Rust 底座的启示

**值得吸收**

1. **Agent Runtime ≠ LLM Client**：编排层独立  
2. **Checkpointer 接口**（get/put/list + thread_id）  
3. **Interrupt 作为一等原语**，强制与持久化绑定  
4. **State + Reducer** 明确并发写语义  
5. Checkpoint 与「通用工作流引擎」（Temporal）分离——LangGraph 管 Agent 图状态，Temporal 管长事务  

**应独立成模块**：`agent-graph` / `agent-checkpoint`，不要塞进 Web Core。

## 8. 待深入

- [ ] Pregel 一步调度与 pending_writes  
- [ ] Store vs Checkpoint 边界  
- [ ] 与 Temporal 组合的官方模式
