# ADR-015：AuthGateway + 伞形消费示例

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-013 / ADR-014

## 决定

1. **`AuthGateway`**：类型擦除登录/鉴权接口；`AuthService<U,S>` 实现之。  
2. Web Extractor / Handler 注入 **`Inject<dyn AuthGateway>`**（经 `ContainerBuilder::bind`），**不**再绑定 `Memory*` 具体类型。  
3. `basic-api --features postgres` 同时使用 `PgUserDirectory` + `PgSessionStore` + 业务表 Migration。  
4. **`examples/forge-api`**：仅依赖伞形 `forge`（`web` + `data` + `auth-web`），证明业务可不点名子 crate。

## 不做什么

- 强制所有示例迁到伞形  
- 在 Gateway 上暴露改权/停用（仍走具体 `AuthService`）

## 验收

- [x] `CurrentUser` 解析 `dyn AuthGateway`  
- [x] `basic-api` / `golden-path` / `forge-api` 编译  
- [x] `forge-api` Cargo.toml 无 `forge-web` / `forge-auth` 直接依赖  
- [x] workspace 测试与禁边脚本通过  
