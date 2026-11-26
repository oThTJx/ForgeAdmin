# 审查报告：FastAPIAdmin

| 字段 | 值 |
|------|----|
| 路径 | `references/admin/FastapiAdmin` |
| HEAD | `01d3c08` |
| 远程 | `git@github.com:fastapiadmin/FastapiAdmin.git` |
| 许可证 | MIT（仓库声明） |
| 领域 | 完整中后台快速开发**平台**（Python + Vue3） |
| 日期 | 2026-11-26 |

## 1. 定位

FastAPIAdmin 是 **产品级中后台平台**：后端模块（system/task/monitor/ops/generator/ai）+ Vue3 前端 + 插件发现，而不是嵌入式 Admin 库。

- **解决**：开箱可用的用户/角色/菜单/部门、接口级权限码、数据范围、日志、生成器、运维扩展。
- **不解决**：与业务框架解耦的「可嵌入 Admin 子系统」（对比 SQLAdmin/Django Admin）；声明式 Form/Table Schema（对比 Filament）。
- **样本价值**：研究 **平台如何拆模块、权限如何与 CRUD 耦合、插件如何挂载**；功能清单要以调用链验证深度，不能只看 README。

## 2. 模块边界（证据）

```
backend/app/
  core/          # dependencies, permission, base_crud, discover, security
  modules/
    system/      # auth, user, role, menu, dept, dict, log, …
    task/        # cron / storage workflow
    monitor/ ops/ generator/ ai/ common/
  plugin/        # module_* 动态路由
  api/           # 聚合入口
```

每个业务域常见分层：`controller` / `service` / `crud` / `model` / `schema`——约定清晰，偏「脚手架生成」风格。

## 3. 核心调用链：登录 → 权限 → 数据操作

### 3.1 登录

`modules/system/auth/controller.py`：`POST /auth/login` → `LoginService.authenticate_user`；另有 refresh、验证码、OAuth、微信等。

### 3.2 认证（JWT + Redis Session）

```43:49:references/admin/FastapiAdmin/backend/app/core/dependencies.py
async def get_current_user(...) -> AuthSchema:
    return await _authenticate(token, db, redis)
```

`_authenticate`（90–189）：解码 JWT → Redis `USER_SESSION` → 滑动续期/绝对上限 → 加载用户 → 返回 `AuthSchema(user, permissions, menu_ids)`。

要点：权限码与菜单 ID **缓存进 session**，请求侧做集合包含判断，避免每次联表。

#### Session / 权限陈旧（源码已证实，高优先级反例）

| 证据 | 结论 |
|------|------|
| `_authenticate`：`user_status` 来自 Redis；DB 条件仅 `id` + `is_deleted == False` | **不**每请求校验库内最新 `status` |
| `UserService.set_available` / `update` | 改库，**无** Redis Session 撤销 |
| `RoleService.set_permission` | 改菜单/数据范围，**无**关联 Session 刷新 |
| `OnlineService.delete_online` / `clear` | 可踢会话，但是运维入口，**未**挂到停用/改权主路径 |

在已检查路径上：用户停用或角色改权后，既有 Session 可能仍带旧 `user_status`/`permissions`。自研约束见 [ADR-002](../../architecture/ADR-002-authz-and-session.md)。

### 3.3 接口权限：`AuthPermission`（Depends/Security）

```192:234:references/admin/FastapiAdmin/backend/app/core/dependencies.py
class AuthPermission:
    async def __call__(self, auth: AuthSchema = Depends(get_current_user)) -> AuthSchema:
        if user.is_superuser: return auth
        # permissions 列表任一命中；支持 * / *:*:*
        if not any(perm in user_permissions for perm in self.permissions):
            raise CustomException(... NO_PERMISSION)
```

控制器用法（插件示例）：`Security(AuthPermission(["module_example:demo:query"]))`——**字符串权限码**与菜单/按钮绑定（前端隐藏 + 后端强制）。

### 3.4 数据权限：CRUD 自动注入

`base_crud` 构建查询条件时强制走 `Permission`：

```335:339:references/admin/FastapiAdmin/backend/app/core/base_crud.py
permission_condition = await Permission(self.model, self.auth, self.db)._permission_condition()
if permission_condition is not None:
    conditions.append(permission_condition)
```

`Permission`（`core/permission.py`）：角色 `data_scope` → 仅本人 / 本部门及子部门 / 全部；依赖模型 `created_id` / `created_by.dept_id`。失败时子部门计算 **降级为本部门** 并打日志——安全取向正确。

### 3.5 插件扩展

`core/discover.py`：`app/plugin/module_*/**/controller.py` 扫描 → 导入失败则 **中止启动**（避免半残路由）。`module_xxx` → 前缀 `/xxx`。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| `modules/*` 约定分层 | 业务模块裁剪（物理删除/不挂载） |
| `plugin` + DynamicRouterRegistry | 热插拔式业务扩展 |
| `AuthPermission` 字符串码 | 按钮/接口级 RBAC |
| `Permission` data_scope | 行级数据范围 |
| `base_crud` | 统一列表过滤/软删/权限条件 |
| generator 模块 | 代码生成（深度待下一轮） |

## 5. 测试与工程

- 仓库含大量 `backend/tests/test_integration_*`（此前 inventory 可见）  
- 前后端分离；Docker/脚本齐全  
- **耦合度**：`core.permission` 延迟导入 `system.role/user`——core 与 system 有意隔离，但仍是平台内聚

## 6. 维度评分（中后台平台领域）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 15/20 | 模块约定清楚；平台内聚强，难当「库」复用 |
| 核心实现 | 16/20 | Auth+数据范围进 CRUD 主路径；session 设计有细节 |
| 测试质量 | 12/15 | 集成测覆盖面大（需抽查深度） |
| 安全性 | 12/15 | 双层权限好；**Session 停用/改权不自动失效**（已证实）扣分 |
| 扩展能力 | 8/10 | plugin 发现好；声明式 UI Schema 弱 |
| 工程质量 | 7/10 | 工程可用；组件边界偏应用而非框架 |
| 文档质量 | 3/5 | README 功能导向 |
| 可维护性 | 3/5 | 模块多、重复 CRUD 模式，生成器依赖高 |
| **合计** | **76/100** | |

## 7. 对 Rust 底座的启示

**值得吸收**

1. **接口权限码 + 数据范围** 两层模型（菜单/按钮与行级分离）  
2. **权限条件沉到统一 Repository/CRUD**，避免每个 handler 手写  
3. **插件失败即启动失败** 的严格发现策略  
4. Session 中缓存 permissions，请求 O(1) 校验——**必须**配套撤销/权限版本（见反例）

**应独立 / 勿整平台搬进 Core**

- 运维 SSH、存储工作流、代码生成器、AI 对话：作为 **可选应用模块**  
- Vue 前端契约：可对照 Refine Provider，后端只保证权限与资源 API  

**与 Django Admin 对照**：Django 是「模型策略对象」；FastAPIAdmin 是「权限码驱动的 REST 平台 + 独立前端」。Rust 底座两者思想都要，实现上不宜绑死某一种前端。

## 8. 待深入

- [x] 停用/改权是否失效 Session → **否（主路径）**；见上文反例与 ADR-002  
- [ ] 菜单树如何生成 permission 码与前端路由  
- [ ] generator 产出代码与手写模块一致性  
- [ ] AI 模块与主权限体系耦合点
