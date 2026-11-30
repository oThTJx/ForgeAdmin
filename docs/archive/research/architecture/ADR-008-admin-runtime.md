# ADR-008：Admin Runtime 最小切片

- **状态**：Accepted（切片通过）
- **日期**：2026-11-26
- **前置**：ADR-002/004/005/006/007

## 决定

V1 **不做**完整 UI Schema / 前端绑定，先做后端管理契约：

1. `ResourceDefinition`：id、capabilities、字段名白名单  
2. `ResourceDataProvider`：list / find（可扩展 create/update）  
3. **四维授权钩子**（Resource + Action + Record + Field，Field 见 ADR-013）：  
   - `can_access_resource` / `can_action`  
   - `record_scope()` → 查询约束  
   - `authorize_record` 用于单条  
   - `authorize_field` / `project_record` 用于字段剥离  
4. `UserQuery` → Policy 管道 → `SecuredQuery`（类型边界，防裸查）  
5. 一个示例 Resource：`notes`（内存），含 `publish` Action  
6. 经应用侧 contribution / 直接 `AdminRuntime::register`；`forge-module` 不依赖 admin  

## 不做什么

Filament 级 Form DSL、批量导出、Outbox、完整 ABAC 引擎。

## 验收

- [x] 无 Resource 权限 → list 拒绝  
- [x] Record Scope 过滤越权行  
- [x] 直接 find 越权 id → 空（不泄露存在）  
- [x] Action 无权限 / 未声明 → 拒绝  
- [x] Field 无权限 → 响应剥离该键（ADR-013）  
- [x] 不引 `forge-admin` 时 Kernel/`basic-api` 仍可裁剪  

