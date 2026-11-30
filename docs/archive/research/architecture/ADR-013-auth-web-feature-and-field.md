# ADR-013：Auth `web` Feature + Admin Field 维

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-007 / ADR-008

## 决定

### 1. Auth / Admin 对 Web 可选

- `forge-auth`、`forge-admin` 默认 feature **`web`** 打开 HTTP 映射与 Extractor。  
- `--no-default-features` 时**不**依赖 `forge-web` / `http`，Session / Policy 仍可用（Jobs、Agent、CLI）。  
- `From<*Error> for WebError`、`CurrentUser` / `BearerToken` 仅在 `web` 下编译。

### 2. Admin Field 授权（第四维补齐）

- `ResourceDefinition.field_permissions`：`字段名 → permission 码`；未列出的字段在 `fields` 白名单内默认可见。  
- `AdminPolicy::authorize_field` + `project_record`：list/view 返回前剥除无权限字段。  
- Deny by Default：不在 `fields` 白名单的键一律剥离。

### 3. basic-api Postgres 可选

- 默认仍用 `MemoryDatabase`。  
- feature `postgres` + `FORGE_DATABASE_URL` 时走 `forge-data-postgres` + Migration。

## 不做什么

- 列级加密、动态 Field ACL UI、按 Action 区分读/写字段矩阵（可后续）。

## 验收

- [x] `cargo check -p forge-auth --no-default-features` 无 `forge-web`  
- [x] `cargo check -p forge-admin --no-default-features` 无 `forge-web`  
- [x] Field：无字段权限 → 响应中无该键；有权限 → 保留  
- [x] `basic-api` 默认 memory；`postgres` feature 可编译  
