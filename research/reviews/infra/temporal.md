# 审查报告：Temporal Server

| 字段 | 值 |
|------|----|
| 路径 | `references/infra/temporal` |
| HEAD | `67959df` |
| 远程 | `git@github.com:temporalio/temporal.git` |
| 许可证 | MIT |
| 领域 | **通用持久化执行平台**（Infra，非 Agent Framework） |
| 日期 | 2026-11-26 |

## 1. 定位

Temporal Server 提供 **durable execution**：用事件溯源保证工作流在进程崩溃后仍可正确推进；用户代码跑在自托管 Worker 中。

- **解决**：长跑工作流、重试、定时器、故障恢复、大规模并发执行。
- **不解决**：LLM/Agent 语义、Prompt/Eval、Admin UI 业务平台。
- **样本价值**：证明「Agent 图 Checkpointer」与「通用工作流引擎」必须分开；Pydantic AI 的 `durable_exec/temporal` 是正确边界示范。

## 2. 模块边界（证据）

集群角色（`docs/architecture/README.md` + `service/`）：

| 服务 | 职责 |
|------|------|
| `frontend` | 对外 gRPC 入口 |
| `history` | 单执行事件历史、Mutable State、Transfer/Timer 任务 |
| `matching` | Task Queue，供 Worker 拉取 |
| `worker` | 集群内部维护工作流（扫描、调度器等） |

用户侧：Application + **SDK Worker**（不在本仓库）轮询 Matching、执行 Workflow/Activity。

## 3. 核心调用链（概念级，有架构文档证据）

设计前提（架构 README）：

1. **事件溯源**：每执行一条 append-only History；状态可由重放重建  
2. **Workflow 确定性 / Activity 有副作用**：副作用隔离在 Activity  
3. **用户代码外置**：集群不执行业务逻辑，只调度任务  

History 处理请求时（`docs/architecture/history-service.md`）：

1. 推导新 History Events 并追加  
2. 需要推进则创建 Transfer Task → Matching 入队 Workflow/Activity Task  
3. 或创建 Timer Task，到期后再生成 Workflow Task  

序列示例：`StartWorkflow` → WT → `ScheduleActivity` → AT → `ActivityComplete` → WT → `StartTimer` → …  

**与 LangGraph 对比**：LangGraph Checkpointer 存「图状态快照」；Temporal 存「命令级事件历史 + 可重放」。尺度与保证不同。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| Namespace / Task Queue | 隔离与伸缩 |
| History Shards | 固定分片扩展并发执行数 |
| SDK 多语言 | Worker 生态 |
| Visibility / Archival / Replication | 运维与多活 |
| Search Attributes / Signals / Updates | 运行时交互 |

## 5. 测试与工程

- `service/history` 大量 mock MutableState 单测  
- `temporaltest`、replay tester、架构文档完善  
- Go 单体巨型仓库；底座应 **对接 SDK**，不要 fork Server

## 6. 维度评分（持久化执行 Infra）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 20/20 | Frontend/History/Matching 分离教科书级 |
| 核心实现 | 18/20 | 事件溯源+分片+一致性文档与实现匹配 |
| 测试质量 | 14/15 | 历史/匹配/扫描测试密集 |
| 安全性 | 12/15 | 集群安全多在部署/TLS/鉴权层 |
| 扩展能力 | 9/10 | SDK/命名空间/可见性 |
| 工程质量 | 9/10 | 成熟运维工具（tdbg 等） |
| 文档质量 | 5/5 | `docs/architecture` 极强 |
| 可维护性 | 3/5 | 服务器本身极复杂——应消费而非复刻 |
| **合计** | **90/100** | |

## 7. 对 Rust 底座的启示

**值得吸收（作为边界与对接）**

1. Durable 执行 = **外部平台**，Agent Runtime 通过适配器接入  
2. Workflow/Activity 分离思想可用于「可重试副作用」建模  
3. 不要在 Rust 底座内重写 History/Matching  

**明确排除**

- 把 Temporal 当成 LangGraph 替代品  
- 把 Temporal 当成后台 Job 队列的默认实现（可用更轻 Queue；长事务再上 Temporal）

## 8. 待深入

- [ ] SDK-core 与 Server 的任务协议细节  
- [ ] Reset / Continue-As-New 语义  
- [ ] 与 Rust Temporal SDK 成熟度对照（实现阶段再评）
