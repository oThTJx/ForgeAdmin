# ADR-002：授权四维与 Session 失效契约

- **状态**：Accepted（设计裁决，待实现验证）
- **日期**：2026-11-26
- **依据**：Filament（功能授权 ≠ 查询作用域）；Refine Access Control；FastAPIAdmin 双层权限；**本地源码确认的 Session 陈旧问题**

## 背景

管理类系统常把「菜单权限」当成全部安全模型。Round-1 与后续源码核对表明：必须拆开操作权、记录权与数据可见范围；且「登录时缓存权限」若无失效协议，会导致停用/改权后旧 Session 仍有效。

### 反例（源码已证实）

样本：`references/admin/FastapiAdmin`

| 路径 | 行为 |
|------|------|
| `backend/app/core/dependencies.py` `_authenticate` | 用 Redis `user_status` / `permissions`；DB 仅 `id` + `is_deleted`，**不校验库内最新 status** |
| `UserService.set_available` / `update` | 改库，**不**撤销 Session |
| `RoleService.set_permission` | 改菜单/数据范围，**不**刷新关联 Session |
| `OnlineService.delete_online` | 可踢会话，但是运维入口，**未**挂到停用/改权主路径 |

**裁决**：这不是「实现细节待查」，而是自研 Auth 必须避免的设计缺口。

## 决定

### 1. 授权四维（不可合并）

| 维度 | 问题 | 示例 |
|------|------|------|
| **Resource Access** | 能否进入某类资源/模块 | 能否打开「订单管理」 |
| **Action Authorization** | 能否执行某操作 | 能否「审核」「退款」 |
| **Record Authorization** | 能否操作**这一条**记录 | 能否改订单 #42 |
| **Data Scope** | 列表/查询默认能看见哪些行 | 仅本部门订单 |

规则：

- 菜单/按钮可见 ≠ Record 授权 ≠ Data Scope。
- Web / Admin / Agent Tool / Job **共用**同一套授权原语；入口只做身份与上下文装配。
- Data Scope 必须能组合进统一查询契约（未来 Data Runtime），禁止仅靠前端过滤。

### 2. 授权响应形态

- 原语返回 **允许/拒绝 + 可选原因码**（借鉴 Filament `AuthorizationResponse` 思想），不只是 `bool`。
- 缺省策略：**未声明的 Action 默认拒绝**（生产配置）；开发环境可显式 opt-in 宽松模式。禁止「没有 Policy 就放行」成为默认生产行为。

### 3. Session / Token 与权限快照

允许登录时缓存权限以降低热路径成本，但必须满足下列**失效契约**（满足其一或组合，产品需选定并测通）：

| 高风险变更 | 最低要求 |
|------------|----------|
| 用户停用 / 删除 / 锁定 | **立即**使该用户全部有效 Session 失效，或认证路径每次校验**权威源**状态 |
| 密码重置 / 强制下线 | 同上 |
| 角色权限 / 数据范围变更 | 关联用户 Session **失效或版本递增**；认证时比对 `perm_version` |
| Refresh Token 重放 | 轮换；旧 refresh 再用则撤销会话族（FastAPIAdmin 有正向样本） |

**禁止**：

- 仅信任 Session 内 `user_status` / `permissions`，而 DB 查询不覆盖 status/版本；
- 把停用依赖「管理员记得去在线用户页踢人」。

### 4. 分层职责

| 层 | 职责 |
|----|------|
| Kernel | `Identity`、`AuthorizationDecision`、Session/Token **契约**、版本/撤销钩子 |
| Web | 认证中间件/Extractor；把 Identity 放入 RequestContext |
| Admin | Resource/Action 元数据与策略绑定；Data Scope 策略注册 |
| 应用服务 | 业务用例内二次 Record 校验；变更后调用撤销/升版 |
| Agent | Tool 级权限与审批；**不**另起一套 RBAC 语义 |

## 不做什么

1. 第一版不绑定具体「JWT+Redis」实现；契约先于存储选型。
2. 不把菜单树生成器放进 Kernel。
3. 不把「超级管理员绕过」做成无法审计的隐式全局开关（若有 bypass，必须可观测）。

## 验收（设计与未来测试）

- [x] 停用后旧 Session 失效（`forge-auth` + 权威 status；见 ADR-007）
- [x] 改权 `perm_version` 后旧 Session 失效（无需人工踢下线）
- [x] 即使忘记 revoke，仅改 status 也会在认证路径被拒绝
- [x] 文档中四维均有独立 API/钩子命名，无「一个 can_access 包打天下」（`forge-admin`）。
- [x] 用例：用户登录后被停用 → 下一请求失败（无需人工踢会话）。
- [x] 用例：角色收回权限 → 下一请求按新权限拒绝（失效或版本校验）。
- [x] 用例：Data Scope 收紧 → 列表不再返回越权行（查询层生效，非仅 UI）。
- [x] 缺省 Policy 缺失时生产路径拒绝（未声明 Action → `action_undeclared`）。

## 后果

- 缓存权限仍可用，但变更路径必须接撤销/升版，认证热路径可能多一次版本或状态读。
- Admin、HTTP、Agent 入口增加统一 Identity 装配成本，换来跨入口一致授权。
