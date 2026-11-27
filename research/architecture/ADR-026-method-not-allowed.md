# ADR-026：405 Method Not Allowed + PUT/PATCH/DELETE

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-005 / ADR-018 / ADR-020

## 决定

- 路由分发：路径能匹配至少一条路由、但 Method 对不上时，返回 **405**（`WebError::MethodNotAllowed` / `method_not_allowed`），并设置 **`Allow`** 为该路径已注册方法列表。  
- 真正无路径匹配时仍为 **404**。  
- `OPTIONS` 在路径存在时仍走中间件栈（CORS preflight，ADR-018）；响应附带 `Allow`。  
- `Router` 增加 `put` / `patch` / `delete` 便捷注册。

## 不做什么

- 不做自动 HEAD←GET 推导。  
- 不做正则 / 通配 method 匹配器。  
- 不改 OpenAPI 从 router 自动推断全部 verb（现有 OperationDoc 仍显式登记）。

## 验收

- [x] 错误 method → 405 + Allow + envelope code  
- [x] 未知 path → 404  
- [x] put/patch/delete 可分发  
