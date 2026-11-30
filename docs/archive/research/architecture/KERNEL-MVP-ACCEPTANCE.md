# Kernel 最小闭环：实现顺序与验收

- **状态**：Kernel MVP 核心已实现；场景 1–10 已有自动化覆盖
- **日期**：2026-11-26
- **目标**：验证 Kernel 语义；**不**实现 Web/Admin/Agent 产品功能

## 1. 实现顺序

| 序 | 内容 | 状态 |
|----|------|------|
| 1 | 基础类型与错误 | done (`forge-core`) |
| 2 | ExecutionContext + 取消传播 | done (`forge-context` + `Cancellation` 父子) |
| 3 | Lifecycle 状态机 | done |
| 4 | Module Registry + DAG | done |
| 5 | DI Singleton / Scoped / Transient | done |
| 6 | Config 加载与校验 | done (`forge-config`) |
| 7 | 多模块启停集成 | done (`forge-module` + `minimal-kernel`) |

## 2. 强制验收场景

| # | 场景 | 覆盖 |
|---|------|------|
| 1 | 100 并发 Singleton 只初始化一次 | `forge-di` `prototype_b` |
| 2 | 两 Scope 隔离 | `prototype_b` |
| 3 | Singleton → Scoped 禁止 | `prototype_c` |
| 4 | 模块依赖环 | `module_lifecycle` |
| 5 | 第 N 模块 init 失败逆序回滚 | `module_lifecycle` |
| 6 | Singleton 初始化失败可观测、不等挂死 | `singleton_failure` |
| 7 | Scope.close 幂等 | `scope_nesting` |
| 8 | shutdown 后拒绝新 Scope / resolve | `prototype_b` + module shutdown |
| 9 | Shutdown 超时强制路径 | `shutdown_timeout` |
| 10 | 子 Scope 关闭不影响父 | `scope_nesting` |

## 3. 门禁勾选

- [x] 场景 1–10 自动化测试
- [x] 无 Kernel → Web/Admin/Agent 依赖
- [x] README 描述 Kernel 示例与测试
- [x] ADR-002 占位：`Identity` / `AuthorizationDecision` / `SessionInvalidation`
- [x] ADR-004：`examples/minimal-kernel` 可裁剪示例

## 4. 通过后的下一步

1. Web + Data **契约** ADR（Inject 见 NOTES-WEB-INJECT）
2. 垂直切片：校验 + 显式事务的 HTTP 资源
3. Auth 存储与 Session 失效选型 ADR
