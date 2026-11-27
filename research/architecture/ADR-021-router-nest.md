# ADR-021：Router::nest（子路由中间件栈）

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-017 / ADR-020

## 决定

- `Router::nest(prefix, child)`：把 child 路由 pattern 拼到 `prefix` 下，注册进父路由表。  
- Child 的 `layer` 包在 `LayeredHandler` 内，于**父层洋葱之后**、handler 之前执行。  
- Pattern 拼接在启动期 `Box::leak` 成 `'static`（与现有 `Route::pattern` 一致）；不引入运行时 path rewrite。

## 不做什么

- 运行时动态 strip-prefix / 剩余路径重写  
- 按 method 的 `route_layer`、正则前缀  
- 嵌套 OpenAPI tag 自动继承 DSL

## 验收

- [x] nest 单测：父层命中 public；子层 Require 拒匿名；带 flag 通过  
- [x] `forge-api`：公开 health/login；受保护区 `AuthSessionMiddleware::required`  
- [x] 现有 middleware / openapi 测通过  
