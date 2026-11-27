# ADR-020：AuthSessionMiddleware + Error Envelope + Logout

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-015 / ADR-017 / ADR-019；NOTES-WEB-INJECT #3

## 决定

### 1. AuthSessionMiddleware（`forge-auth` feature `web`）

- `optional()`：有合法 Bearer 则写入 `AuthSession` + `RequestEnv` Identity；缺失/非法则放行。  
- `required()`：缺失或非法 Bearer → 401。  
- `CurrentUser` 优先复用 extensions 中的 `AuthSession`，避免二次 `authenticate`。

### 2. 错误 JSON 信封

- `WebResponse::from_error` 输出 `{ error, code, message }`；`WebError::code()` 稳定枚举串。  
- 保留顶层 `error` 字符串，旧客户端可读。

### 3. 示例

- `forge-api`：挂 optional AuthSession；`POST /auth/logout`。

## 不做什么

- 按路由组差异化 required（尚无 route group DSL）  
- Refresh token / 多设备会话列表  
- RFC7807 `application/problem+json`

## 验收

- [x] optional / required 中间件单测  
- [x] 401 响应含 `code`  
- [x] `forge-api` logout + AuthSession 层  
- [x] `check-dep-edges` 通过  
