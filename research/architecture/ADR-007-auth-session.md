# ADR-007：Auth / Session 实现（落实 ADR-002）

- **状态**：Accepted
- **日期**：2026-11-26
- **crate**：`forge-auth`（Capability，可裁剪）

## 决定

1. **不**绑定 JWT/Redis；V1 使用不透明 Session ID + 内存实现；Trait 可换 Redis/DB。  
2. 认证热路径 **必须**读权威用户目录：校验 `status` 与 `perm_version`，禁止只信 Session 快照。  
3. 高风险变更双保险：  
   - 停用/删除 → `revoke_user_sessions` + 权威 status 检查  
   - 改权 → `perm_version += 1`（旧 Session 版本不匹配即失效）  
4. Web 通过 `CurrentUser` Extractor 接入（feature `web`，见 ADR-013）；无 Web 时可 `--no-default-features`。Kernel 仅保留 `Identity` / `SessionInvalidation` 占位。  
5. Action 权限用显式 permission 码集合；未声明默认拒绝（本阶段先做 Resource/Action 码，Record/Scope 留给 Admin）。

## 验收

- [x] 登录后停用用户 → 下一请求失败（revoke +/或 session missing）  
- [x] 改权升版 → 旧 Session 因 `perm_version` 失败（无需人工踢下线）  
- [x] 权威 status：未 revoke 仅改 Disabled 仍拒绝  
- [x] `minimal-kernel` 不依赖 `forge-auth`  
