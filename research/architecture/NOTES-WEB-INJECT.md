# 补丁笔记：Web `Inject<T>`（闭合原稿断点）

- **状态**：Draft note（非完整 Web ADR）
- **日期**：2026-11-26
- **前置**：DI 原型 B（Scope）通过后再升格为 Web ADR

## 问题

Handler 需要类型安全地取得服务，且必须绑定**当前请求 Scope**，不能持有裸 `Application` 容器任意 `resolve`。

## 目标 API

```rust
async fn get_user(
    Path(id): Path<UserId>,
    service: Inject<UserService>,
) -> Result<Json<User>, AppError> { ... }
```

`Inject<T>` 在 `FromRequestParts` 阶段从 `RequestContext.scope` 解析：

- Singleton → 经 Scope 委托 Application Container  
- Scoped → 仅当前 Request Scope  
- Transient → 每次 Inject 新建（若注册为 Transient）

## 硬规则

1. `Inject<T>` **不**暴露 `&dyn DynResolver` 给业务。  
2. Handler / 中间件不得 `tokio::spawn` 后继续使用 Scoped `Inject` 结果，除非持有 **ScopeLease**（机制先内部，API 后公开）。  
3. 认证中间件写入 `Identity` 到 Context 后，后续 `Inject` 到的 Scoped 服务才应依赖 Identity；顺序由 Middleware 管道保证。  
4. 禁止在 Adapter 层用 Axum `Extension<Arc<Container>>` 作为业务公开 API（内部 Adapter 可用）。

## 与清理的关系

`execute_request`：业务结果与 `scope.close()` 均执行；cleanup 失败不得丢弃原始错误（见 Web 长文合并策略）。流式 `Body` 未完成前不得无 Lease 关闭 Scope。

## 非目标（本笔记）

路由 DSL、OpenAPI、完整 Middleware 列表、鉴权实现。
