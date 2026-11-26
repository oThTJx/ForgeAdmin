# DI 原型实验记录

- **日期**：2026-11-26  
- **crate**：`crates/forge-di`  
- **策略**：ADR-000（独立设计；仅用 `tokio` + `thiserror`）  
- **结果**：**A/B/C 全部通过**（`cargo test -p forge-di`，12 tests）

## 暂不定死三项（实测结论）

| 项 | 实验结论 |
|----|----------|
| Trait Object 擦除/恢复 | `ArcHolder<T: ?Sized>` + `Arc<dyn Any>` **可行，无 unsafe** |
| Singleton 原语 | `tokio::sync::OnceCell`：并发单飞 OK；等待方 timeout/cancel **不**取消已在跑的 init |
| ScopeLease 公开 API | 本 spike **未做**；仅 Scope close 拒绝新解析 |

## 原型覆盖

- **A**：`bind` / `bind_named`、重复 Key、dyn Trait 解析  
- **B**：100 并发 Singleton、双 Scope 隔离、cancel、shutdown  
- **C**：环依赖、缺失依赖、Singleton→Scoped（直接与经 Transient 传递）

## 未做（后续 Kernel）

- 异步 Factory、显式依赖注入参数、父子 Scope、ResourceJournal、Module 集成  
