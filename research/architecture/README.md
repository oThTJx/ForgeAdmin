# 独立架构决策（ADR）

**状态**：按 ADR 实现 Kernel；仓库可大而全，消费方可裁剪（ADR-004）。  
**策略**：[ADR-000](./ADR-000-independent-design.md) 独立设计 + 成熟库；[ADR-004](./ADR-004-composable-harness.md) Harness 组合。

## 当前进度

| 项 | 状态 |
|----|------|
| Kernel MVP | **通过** |
| Web / Data 契约 + 垂直切片 | **通过**（ADR-005/006，`basic-api`） |
| Auth Session 失效 | **通过**（ADR-007） |
| Admin Resource 切片 | **通过**（ADR-008，`forge-admin`） |
| Agent Runtime 切片 | **通过**（ADR-009，`forge-agent`） |
| 多入口（多端口）抽象 + Admin HTTP | **通过**（ADR-010，`admin-api`） |

**裁剪方式（业务项目）**：Cargo 不依赖未用 Capability + 不注册对应 Module；无需改 Kernel 源码。

## 文档索引

| 文档 | 内容 |
|------|------|
| [ADR-000](./ADR-000-independent-design.md) | 独立设计 + 成熟库 |
| [ADR-001](./ADR-001-subsystem-boundaries.md) | 子系统依赖禁令 |
| [ADR-002](./ADR-002-authz-and-session.md) | 授权四维 + Session |
| [ADR-003](./ADR-003-kernel-object-model.md) | Kernel 对象模型 |
| [ADR-004](./ADR-004-composable-harness.md) | 大而全 × 可裁剪 / Contribution |
| [ADR-005](./ADR-005-web-runtime.md) | Web Runtime 契约 |
| [ADR-006](./ADR-006-data-runtime.md) | Data Runtime 契约 |
| [ADR-007](./ADR-007-auth-session.md) | Auth / Session 失效 |
| [ADR-008](./ADR-008-admin-runtime.md) | Admin Resource / Scope |
| [ADR-009](./ADR-009-agent-runtime.md) | Agent Run / Tool / Checkpoint |
| [ADR-010](./ADR-010-multi-entry.md) | 多入口（多端口）+ 可扩展 attrs |
| [AGENT-OPEN-QUESTIONS](./AGENT-OPEN-QUESTIONS.md) | Agent 问题（已由 ADR-009 裁决） |
| [KERNEL-MVP](./KERNEL-MVP-ACCEPTANCE.md) | Kernel 验收 |
| [DI-SPIKE-EXPERIMENTS](./DI-SPIKE-EXPERIMENTS.md) | DI 实验记录 |
| [DESIGN-EVAL-DI-THROUGH-ADMIN](./DESIGN-EVAL-DI-THROUGH-ADMIN.md) | 长文评审 |
