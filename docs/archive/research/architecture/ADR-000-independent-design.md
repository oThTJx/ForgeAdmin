# ADR-000：独立设计与依赖策略

- **状态**：Accepted
- **日期**：2026-11-26

## 决定

本仓库实现的是**从零设计的独立框架**，不是任何开源项目的 Fork、移植或「Rust 版 XXX」。

| 允许 | 禁止 |
|------|------|
| 从研究样本中抽取**问题与模式**（DI 生命周期、Provider、Checkpoint 等） | 以 Loco / FastAPI / Laravel / FastAPIAdmin / Filament 等为代码底座 |
| 使用 Rust **成熟库**解决基础设施问题（运行时、序列化、错误、HTTP 底层、DB 驱动等） | 为已有成熟轮子重复造（无明确差异时） |
| 其他语言有、Rust 生态缺失时，**参考其行为与 API 语义**自行实现 | 把外部项目源码拷进本仓库当内核 |
| 删除本仓库既有实验代码，按最新 ADR / KERNEL-MVP 重建 | 为保留旧脚手架而迁就过时结构 |

## 成熟库选用原则

1. **Adapter 位**：HTTP、DB、队列、LLM 等通过契约接入；具体 crate 另开选型 ADR。  
2. **Kernel 优先依赖**：`tokio`、`thiserror`、`tracing` 等稳定基础库即可。  
3. **不引入**完整应用框架（如直接依赖 Loco 当内核）。  
4. 选型看维护状态、MSRV、许可证与 API 稳定度，不看 Stars 排名 alone。

## 与研究目录的关系

`references/` 与 `research/reviews/` 仅作对照样本；实现代码不得 `path`/`git` 依赖这些目录中的项目。  
语言与工具链以 `references/docs/rust-official.md` 中的官方文档为基线（Book / std / Cargo / rustc / rustdoc 等），与架构样本分开查阅。

## 后果

- 现有 `base-core` / `base-auth` / `base-admin` 等早期脚手架可删除。  
- 实现从 `forge-di` 原型与 KERNEL-MVP 验收场景重新开始。  
