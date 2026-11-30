# Agent Runtime：开放问题清单（不展开规格）

- **状态**：已由 [ADR-009](./ADR-009-agent-runtime.md) 裁决（Kernel MVP 通过后）
- **日期**：2026-11-26

1. Run / Turn / Step 与 Kernel Scope 树如何映射？取消如何向下传播？  
2. Checkpoint 最小字段集？`put` vs 中间 writes 是否分离？  
3. Tool 有副作用时的幂等键与「不可安全重试」标记？  
4. HITL 中断后恢复：是否禁止重放已完成 Model Turn？  
5. Agent 是否允许持有 DB 事务跨越 Tool/LLM 调用？（默认：**否**）  
6. 流式事件背压与 Scope/Lease？  
7. Trace 事件形状 vs 外置 Langfuse/OTel？  
8. Tool 权限是否复用 ADR-002 四维，还是另加 Tool 维？  

有 Kernel + DI Scope 实测数据后再开 Agent ADR。
