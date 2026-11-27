# ADR-005：Web Runtime 契约

- **状态**：Accepted
- **日期**：2026-11-26
- **前置**：KERNEL-MVP、ADR-001/004、NOTES-WEB-INJECT

## 决定

1. **`forge-web`**：与具体 HTTP 服务器无关的路由、Handler、Extractor、Middleware、Request/Response。  
2. **`forge-web-*`**：Adapter（首个 `forge-web-axum`）。业务模块只依赖 `forge-web`。  
3. 每请求创建 **DI Scope**；`Inject<T>` 仅从该 Scope/Container 解析。  
4. `FromRequestParts`（不消费 Body）与 `FromRequest`（可消费 Body）分离；每 Handler 最多一个 Body Extractor。  
5. Handler 返回值经 `IntoResponse`；错误经 `WebError` 映射，Kernel 不知 HTTP 状态码细节以外的业务语义。  
6. 通过 `ContributionRegistry` 注册应用侧路由类型，不让 `forge-module` 依赖 Web。

## 不做什么（本阶段 / 已移交）

- OpenAPI 骨架 → **ADR-016**（仍无 Schema 代码生成）  
- Middleware / ValidatedJson → **ADR-017**  
- 完整鉴权实现、WebSocket、流式 Body 的公开 ScopeLease API（内部先保证普通响应在 close 前完成）。

## 验收

- [x] 业务示例 `examples/basic-api` 依赖 `forge-web` + `forge-web-axum`，源码无 `use axum::extract`。  
- [x] 两并发请求 Scoped 服务不共享（`forge-web` `router_inject`）。  
- [x] 不引入 `forge-admin` / `forge-agent` 也能跑 HTTP。  
