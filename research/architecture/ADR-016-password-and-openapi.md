# ADR-016：PasswordHasher + OpenAPI 骨架

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-005 / ADR-007 / ADR-014

## 决定

### 1. 可插拔密码哈希

- `PasswordHasher` trait：`hash` / `verify`。  
- 默认 **`PlaintextPasswordHasher`**（示例与单测兼容）。  
- feature **`argon2`** → `Argon2PasswordHasher`（Argon2id）。  
- `AuthService::with_hasher`；登录走 `verify`，种子数据用 `hash_password`。

### 2. OpenAPI 最小骨架（无代码生成）

- `forge-web`：`OpenApiBuilder` 从 `Router::routes()` 生成 OpenAPI 3.0.3 JSON。  
- 可选 `OperationDoc`（summary / tags / operationId）；自动导出 `{param}` path parameters。  
- **不**做请求/响应 Schema 推导、不绑 utoipa 等宏框架（另 ADR）。

## 不做什么

- 强制所有示例改用 Argon2  
- OpenAPI UI（Swagger UI）内嵌  
- 从 Handler 签名反射 JSON Schema  

## 验收

- [x] Plaintext +（feature）Argon2 单测  
- [x] 错密码登录失败；哈希密码登录成功  
- [x] OpenAPI 文档含路由与 path param  
- [x] `forge-api` 暴露 `GET /openapi.json`  
