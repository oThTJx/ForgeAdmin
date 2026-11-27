# ADR-025：SecurityHeaders 中间件

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-017 / ADR-023

## 决定

- `SecurityHeadersMiddleware`：在响应返回前附加基线安全头。  
- **默认开启**：`X-Frame-Options: DENY`、`X-Content-Type-Options: nosniff`、`Referrer-Policy: no-referrer`。  
- **默认关闭（可链式打开）**：`Content-Security-Policy`、`Permissions-Policy`（JSON API 常被过严 CSP 误伤）。  
- `forge-api` 默认挂上该层（与 CORS / 限流 / 超时并列）。

## 不做什么

- 不做 HSTS（需 TLS 终止上下文，留给部署层 / 反向代理）。  
- 不做按路由差异化头表 DSL。  
- 不做浏览器指纹 / 反爬。

## 验收

- [x] 默认头 + 可选 CSP / Permissions-Policy 单测  
- [x] `forge-api` 挂载 `SecurityHeadersMiddleware`  
