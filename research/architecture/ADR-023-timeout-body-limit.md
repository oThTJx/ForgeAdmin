# ADR-023：请求超时中间件 + Body 上限

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-017 / ADR-020 / ADR-022

## 决定

- `TimeoutMiddleware`：对内层洋葱 `tokio::time::timeout`；超时返回 `WebError::GatewayTimeout`（HTTP 504 / `gateway_timeout`）。  
- `WebError::PayloadTooLarge`（HTTP 413 / `payload_too_large`）用于请求体超限。  
- `ForgeAxumState::max_body_bytes`（默认 2 MiB）：Axum adapter 读 body 时截断并映射为 413，不再静默 500。  
- `ForgeAxumState::new` 为推荐构造；`basic-api` / `golden-path` / `forge-api` 统一走 `serve`。  
- `forge-api` 默认挂 30s `TimeoutMiddleware`。

## 不做什么

- 不做按路由差异化超时 DSL（可用 nest 分包层）。  
- 不做流式 / multipart 专用限流器。  
- 不做全局 drain 强制超时（仍属后续 Ops）。

## 验收

- [x] Timeout 单测：慢 handler → 504  
- [x] Body 超限集成测：oneshot → 413 + `payload_too_large`  
- [x] 示例改用 `ForgeAxumState::new` + `serve`  
