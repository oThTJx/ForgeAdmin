# 多租户基础设计（Tenant As A Mandatory Dimension）

> **Superseded as live guidance.** Decision accepted in
> [`ADR-031`](../../ADR/031-foundational-multi-tenancy.md); MT1–MT4 implemented.
> Live mode is `FORGE_TENANT_MODE=single|multi` only; `TenantScope` is
> `Tenant | Global` (no `SingleTenant`). §1 “现状” paragraphs describe the
> pre-ADR world — do not treat them as current constraints.

**Status:** Accepted via ADR-031 (draft text retained for history)
**Date:** 2026-12-14
**Owner:** System / Platform data plane
**Decision record:** `docs/ADR/031-foundational-multi-tenancy.md`
**Depends on:** ADR-021, ADR-025, ADR-028（D5 被本设计取代）, ADR-030
**Plans:** MT1–MT4 under `docs/superpowers/plans/2026-12-14-multi-tenancy-*`

## 1. 审查结论

租户能力今天存在，但不是底层维度，而是可选行过滤，且覆盖不均：

1. 当前的两值租户模式（本设计移除；现状细节见 ADR-031 Context）才启用租户属性与
   `tenant_id` 行字段；`docs/ops/MULTI-TENANCY.md` 明确写「dept row scope，不是
   SaaS 租户产品」。
2. ADR-028 D5 明确让角色与菜单保持部署级，并**拒绝**角色租户化。
3. `forge_jobs`、`forge_job_runs`、`forge_job_schedules`、`forge_outbox`、
   `forge_audit`、`forge_notifications`、`forge_sessions`、`forge_login_logs`
   以及消息投递/模板/退订等表没有租户列；`EventEnvelope`、`JobEnvelope`
   没有租户；存储对象键是 `uploads/{uuid}`。
4. `read_tenant_scope_from_identity` 在缺失租户声明时返回 `SingleTenant`，
   多个模块在旧两值模式下静默回退 `"default"`。
5. ADR-030 已按「租户感知的授权/设置」写方案，但成员关系、租户角色和租户感知的
   设置表都还没有落地；旧 `forge_params` 无租户维度且将在 cutover 中删除。

本设计把租户变成**强制维度**：单租户部署也走同一套逻辑（固定 `default`），
不再出现「这里校验、那里缺失」。

### 1.1 工程立场（高于个别点子）

干系人意见是输入，不是上限。对照 OWASP / AWS SaaS on Postgres / WorkOS RBAC /
主流 shared-schema + RLS 实践，本设计主动拒绝「以后再补」的捷径：

- **最佳实践优先于省事**；能在 pre-1.0 基线重建里一次做对的，不拆成二期债。
- **不为方便留双路径**（header + 会话、模板热引用跨租户、空串冒充全局等）。
- **需要重构就重构**（角色表拆分、settings scope 模型、RLS、会话判别式）。

## 2. 目标与非目标

### 2.1 目标

1. 租户所属表带**真实** `tenant_id`（非空、非 `''`）；全局数据是**独立表白名单**
   或带显式 `scope` 列，禁止用空串哨兵表示全局。
2. 模式 `single | multi`：`single` 固定 `default`；`multi` 缺失有效租户即失败。
3. 成员关系权威；`attrs.tenant` / 请求头退役；平台管理员与 membership 互斥。
4. 会话 `TenantBinding`；切换租户/应用轮换 session + Origin；`Global` 仅白名单。
5. **Hybrid RBAC**：`forge_role_templates`（平台蓝图）+ `forge_roles`（始终租户
   所属）；建租户时**克隆**模板；成员只挂租户角色 id。菜单定义全局；权限码全局。
6. settings：`scope` + 可空 `tenant_id`（CHECK）；Contribution、写 ACL、审计、
   DB revision。
7. 信封/任务/审计/通知/消息/存储/AI 全链路租户；store API 对租户数据不接受
   `Option<TenantId>`。
8. **应用层过滤 + Postgres RLS 同批落地**（本 cutover，不是 Phase-2）。
9. 跨租户仅平台显式上下文 + 审计；每模块隔离测试 + schema/信封/RLS 门禁。

### 2.2 非目标

- 不做 DB-per-tenant / schema-per-tenant；共享库 + 行隔离 + RLS。
- 不做席位计费、订阅、租户售卖。
- 不做租户级菜单定义覆盖。
- 不做自动历史数据迁移：pre-1.0 基线重建。
- 不做成员邀请入驻流（本期直接写 membership）。
- 不把租户加进所有指标标签。
- **不做**「模板热引用、一改全站」的跨租户耦合；需要统一升级时用显式
  re-sync 动作（开放，非本期默认）。

## 3. 租户模型

### 3.1 基本概念

| 概念 | 定义 |
|---|---|
| 租户 | `forge_tenants` 行；`id` 为规范化小写 `[a-z0-9_-]`；`default` 保留 |
| 模式 | `single`：固定 `default`，无租户选择；`multi`：必须解析有效租户 |
| 有效租户 | 会话绑定的租户；平台运营可显式选择任一启用租户或全局 |
| 成员关系 | `forge_user_tenants(user_id, tenant_id, role_ids, dept_id, status)` |
| 全局数据 | 无 `tenant_id` 的白名单表（租户注册表、菜单定义、迁移账本、角色模板）或带 `scope=deployment` 且 `tenant_id IS NULL` 的行 |

**禁止** `tenant_id = ''` 表示全局。租户所属行的 `tenant_id` 永远是真实 id（含
`default`）。部署级行用 `scope` + `NULL`，或根本没有该列。

### 3.2 身份与会话

- 会话：`tenant: TenantBinding`（`Tenant(id)` | `Global`）显式判别式落库，
  **不用**空 `tenant_id` 表示 Global。`single` 固定 `Tenant(default)`。
- `is_platform_admin` 与 membership **互斥**。
- 登录：平台管理员选 `Global` → 仅平台控制台；选具体租户 → ADR-030 应用流。
  普通用户按 membership 0/1/多 处理。
- `Global` 仅白名单路由；禁止 `Global + 业务 app`。
- `POST /admin/session/tenant|app`：轮换 session token + Origin 校验。
- 权限随**本租户角色**变更刷新；停用成员/租户撤销会话。

### 3.3 租户生命周期

- 停用：阻登录与新请求，撤销会话，保留数据。
- 删除：有成员/部门/业务数据则拒绝；`default` 不可删。
- **创建租户**：在同一事务内从 `forge_role_templates` **克隆**默认角色到
  `forge_roles`（带 `source_template_id` 溯源）；再写种子 membership。
- `ensure_tenant` 仅明确创建路径；请求路径不得隐式建租户。
- 跨租户读写：显式租户上下文 + 审计；DB 侧用受约束的平台策略，不在请求角色上
  开 `BYPASSRLS`。

## 4. RBAC、菜单与设置

### 4.1 角色（Hybrid templates → clone）

对齐 WorkOS「模板 + 租户角色」成熟模型，拒绝「空串租户 + 热引用」捷径：

| 表 | 含义 |
|---|---|
| `forge_role_templates` | 平台蓝图；无 `tenant_id`；存 `menu_ids`/`data_scope`（无 `permissions` 列） |
| `forge_roles` | 始终有真实 `tenant_id`；可选 `source_template_id`；同样无 `permissions` 列 |

- 建租户时克隆模板 → 租户角色；成员 `role_ids` **只允许**本租户 `forge_roles`
  id。禁止把 template id 写进 membership。
- 权限码仍由 `menu_ids` 派生（ADR-028 D1）；派生结果与 data_scope 物化到
  **membership/session**，不是角色表列。
- 租户管理员编辑本租户角色；改模板**不会**自动改已有租户（避免跨租户漂移）。
  显式「从模板 re-sync」可作为后续平台动作，默认不做。
- 平台 `*` 只来自 `is_platform_admin` 标志，不来自某条 membership 角色。
- `forge_user_extras` / `forge_users.permissions` 删除。
- 部门 `tenant_id` 强制同租户；权限码全局。

### 4.2 菜单

- 菜单定义保持全局；可见性 = 定义 ∩ 租户角色 `menu_ids` ∩ 应用作用域。
- 写菜单仍限平台；租户级菜单覆盖不在本期。

### 4.3 设置

```
forge_settings(
  id, scope text check (scope in ('deployment','tenant')),
  tenant_id text,  -- NULL iff deployment
  key, value jsonb, remark, updated_at_unix_ms,
  check (
    (scope = 'deployment' and tenant_id is null) or
    (scope = 'tenant' and tenant_id is not null and tenant_id <> '')
  ),
  unique nulls not distinct (scope, tenant_id, key)
)
```

- `forge_params` 与旧表面删除；`SettingsKeyContribution` 固定槽（key 命名
  `{owner}.{area}.{name}` + group / i18n / type / scope / default）。
- 写 ACL：`settings.deployment.write` / `settings.tenant.write`；审计；DB
  revision 权威。
- `ui.multi_app.enabled`：deployment。

### 4.4 租户 UI 规则

租户 UI 是**模式 × 操作者**的投影，不是 schema 或后端的条件分支。表字段、
校验与存储始终存在；隐藏只影响呈现，绝不影响授权。

| 模式 | 操作者 | 列表租户列/筛选 | 新建/编辑租户项 | 租户切换器 |
|---|---|---|---|---|
| `single` | 任何人 | 隐藏 | 隐藏；服务端写 `default` | 隐藏 |
| `multi` | 平台管理员 | 显示 | 显示（租户/全局选择） | 显示 |
| `multi` | 租户用户 | 隐藏 | 隐藏；固定为会话租户 | 隐藏 |

强制规则：

1. 前端只通过共享策略（现有 `resolveTenantUiPolicy` 扩展）判断，不在页面里
   手写 `if tenantMode`；`tenant_id` 在资源派生中保持只读、非表单。
2. 客户端提交的租户字段一律不被信任：单租户写 `default`，多租户写会话租户；
   试图改写其他租户返回 `tenant_mismatch`。
3. 列表、表单、筛选、导入/导出、任务/审计/通知/设置页全部遵循同一规则。
4. 平台注册表、租户管理、全局设置等平台专属页面本来就只对平台管理员可见，
   不受此表影响。
5. 租户用户在头部/个人页看到**只读的租户名称**，没有租户下拉；平台管理员看到
   切换器。单租户不显示租户标识。
6. 设置页遵循同一投影：平台管理员编辑 deployment 默认值并可选择租户覆盖；
   租户管理员只编辑本租户值，看不到 deployment 行；`single` 不显示租户选择。

## 5. 数据平面

### 5.1 不变量

1. 租户所属表：`tenant_id text not null`（真实 id，默认 `'default'` 仅作列默认）；
   **禁止空串**；查询/写入必须带租户；store 方法签名接受具体 `TenantId`。
2. 唯一键包含租户。
3. 全局表进白名单（无 `tenant_id` 列）；带 scope 的表用 CHECK，不用 `''`。
4. `multi` 缺失有效租户是错误；跨租户 `404/403`。
5. **RLS**：租户表 `ENABLE` + `FORCE ROW LEVEL SECURITY`；事务内
   `set_config('app.tenant_id', $id, true)`；请求连接角色无 `BYPASSRLS`。

### 5.2 现状缺口与目标（审查所得）

| 面 | 现状 | 目标 |
|---|---|---|
| jobs / runs / dead / schedules | 无 `tenant_id`，`JobEnvelope` 无租户 | 行与信封都有租户；`Global` 仅平台任务；调度按租户 |
| outbox | `EventEnvelope`/`forge_outbox` 无租户 | 信封与行都带租户；relay 透传 |
| audit | `forge_audit`/`AuditEntry` 无租户 | 带租户；跨租户读需平台上下文并审计 |
| notifications | 无租户 | 带租户，查询过滤 |
| messaging deliveries/templates/opt-outs/preferences/suppressions/idempotency | 无租户（仅 audience_json 内有） | 表与唯一键都带租户 |
| sessions / login logs | 无租户 | 会话带绑定租户；登录日志记录尝试租户 |
| storage | 行有租户；对象键 `uploads/{uuid}` | 键 `tenant/{tenant}/...`；上传意图/签名 URL 校验租户 |
| AI | 调用/用量有租户；`forge_ai_attempt` 无 | attempt 带租户；`multi` 下无租户调用拒绝 |
| assistant | 部分任务路径丢弃租户 | job/run/audit 全链路透传 |
| case-analysis | 构造时固定单租户 | 按 `ModuleContext.tenant` 每请求 |
| API keys | `forge_api_keys` 只有 actor/scopes，无租户 | `scope` + 可空 `tenant_id`；认证得到 `TenantBinding`；租户键不得超出签发者成员权限；deployment 键仅平台 |
| realtime WS | hub 只按 `user_id` 订阅 | 订阅键 `(user, TenantBinding)`；消息带租户；切租户重订阅；不跨租户投递 |
| search / index | 无运行期搜索栈；`docs/ops/SEARCH.md` 已有规则 | 任何 L0/L1/L2 搜索都继承租户过滤；KB 检索同时带 audience；禁止跨租户结果 |
| cache | 无租户键 | 采用时强制 `tenant:` 前缀；配置修订分租户 |
| metrics | 无租户 | 只允许有界平台看板查询，不做全局标签 |

### 5.3 信封与任务

- `EventEnvelope` 增加 `tenant: TenantScope`（`Tenant(TenantId)` 或 `Global`）；
  业务事件禁止 `Global`，平台事件显式 `Global`。
- `JobEnvelope` / `JobInvokeContext` 增加租户；job 唯一键包含租户；
  job runs / dead letter 行带租户。
- 调度行带租户；调度器 enqueue 时写租户；worker 处理器从上下文取租户，
  不再从 payload 里猜。
- outbox relay 原样透传；listener 与 handler 都收到租户。

### 5.4 存储

- 行：`forge_files`、`forge_file_upload_intents` 已有 `tenant_id`，补唯一与索引。
- 键：`tenant/{tenant_id}/uploads/{uuid}`；上传意图签发时绑定租户；
  下载/签名 URL 校验当前租户。
- 旧对象不迁移：基线重建后按新键重新上传。

## 6. 运行时流程

### 6.1 登录

```
auth user
if platform(*):
    choose Global -> bind Global; app_key = platform-only / unbound for business
                 -> platform console (no business app flow)
    choose Tenant(id) -> bind Tenant; then ADR-030 app flow
else memberships(active, tenant active)
    0 -> reject tenant_required
    1 -> bind Tenant
    >1 -> tenant picker
then (only when Tenant bound): ADR-030 app flow
```

### 6.2 请求

```
auth session -> TenantBinding
  Global -> global-route allowlist only; else 403 tenant_required
  Tenant -> app(session, 校验) -> route scope
         -> permission(membership) -> handler(ModuleContext.tenant)
```

- `multi` 缺失租户：`403 tenant_required`。
- 租户停用：`403 tenant_disabled`，并撤销会话。
- 平台运营全局上下文：只允许白名单全局操作；业务读写与业务 `app_key` 必须先选租户。
- 切换租户/应用：轮换 session token + Origin 校验。

### 6.3 异步

- 入队/出箱时写租户；relay 与 worker 透传；处理器上下文带租户。
- 失败重试与 dead letter 行保留租户，便于按租户排查。
- 跨租户批量任务只允许平台运营显式创建，并写审计。
- 实时 WebSocket：`GET /realtime/ws` 的 hello 携带 `TenantBinding`；订阅键为
  `(user, binding)`；消息携带租户；切租户/轮换会话后客户端重连；`Global` 只收
  平台事件；服务端绝不向租户连接投递其他租户消息。

## 7. 安全与错误语义

| 场景 | 结果 |
|---|---|
| multi 模式缺失有效租户 | `403 tenant_required` |
| 租户停用 | `403 tenant_disabled`；撤销会话 |
| 用户无有效成员关系 | 登录拒绝 `tenant_required` |
| 非平台用户访问其他租户 | `404/403`，不泄露存在性 |
| 平台运营跨租户读写 | 允许但必须显式租户 + 审计 |
| `Global` 访问业务 API / 绑定业务 app | `403 tenant_required` |
| 业务事件声明 `Global` | 启动/构造失败 |
| 无租户的 job 入队 | 构造失败（平台任务显式 `Global`） |
| 全局表写入 | 仅平台运营；否则拒绝 |
| `is_platform_admin` 同时挂 membership | 拒绝写入 |
| 租户用户写 deployment 设置 / 写他人租户设置 | `403` |
| 把 template id 写进 membership | 拒绝 |
| 请求角色 `BYPASSRLS` | 禁止；迁移用独立特权角色 |

## 8. 迁移与种子

1. **基线下沉**：租户列、成员关系、`forge_role_templates`/`forge_roles` 拆分、
   settings scope 模型、信封列、**RLS 策略**全部进入 baseline（local v1）。
   旧库重建；无 ALTER 兼容。
2. `UPGRADING.md`：env、membership、角色克隆模型、存储键、会话判别式、RLS、
   旧库重建。
3. 种子：`default` 租户；平台 templates；克隆出 default 租户角色；租户管理员
   membership；演示第二租户（同样克隆）；菜单全局。
4. 与 ADR-030 W3 授权表同一 cutover；一次重建。

## 9. 门禁与测试

- AdminResource / schema：租户列或白名单；禁止空串 `tenant_id` 约定。
- 信封门禁；业务不得构造 `Global`。
- **RLS 门禁**：租户表 FORCE RLS；策略存在；请求角色非 bypass；缺
  `app.tenant_id` fail-closed 探测。
- 每模块跨租户隔离（应用层 + 故意漏 WHERE 仍被 RLS 挡住的负例）。
- 横切与前端 e2e；`check-docs-claims` 在实现完成前不得宣称「完整 SaaS」。

## 10. 波次

| 波次 | 内容 | 计划 |
|---|---|---|
| MT1 | 模式、成员、会话判别式、租户生命周期、登录选择 | `plans/2026-12-14-multi-tenancy-mt1-identity-membership.md` |
| MT2 | 模板表 + 租户角色克隆、菜单、设置 scope 面 | `plans/2026-12-14-multi-tenancy-mt2-rbac-settings.md` |
| MT3 | 数据平面信封 + **Postgres RLS** + 横切租户列 | `plans/2026-12-14-multi-tenancy-mt3-data-plane.md` |
| MT4 | 门禁收口、种子、前端、文档、e2e | `plans/2026-12-14-multi-tenancy-mt4-gates-seeds-frontend.md` |

MT1 →（MT2 ∥ MT3）→ MT4。W3 依赖 MT1/MT2；W2 依赖 MT3 信封（RLS 已同批）。

## 11. 文档与既有决策

- ADR-028 D5（角色/菜单部署级）被本设计取代；加 amendment。
- `docs/ops/MULTI-TENANCY.md` 重写：从「可选行过滤」改为「强制维度 + 单租户模式」。
- ADR-030 的租户段落改为引用本设计，不再自带租户规则。
- `docs/CONFIGURATION.md`：`FORGE_TENANT_MODE=single|multi`（旧值移除）。
- `docs/STANDARDS.md` / `docs/MODULE-AUTHORING.md`：租户列、信封、存储键、
  跨租户测试成为模块准入条件。
- `docs/USER-GUIDE.md` / `docs/FRONTENDS.md`：租户选择/切换与成员管理。

## 12. 已决议与开放

已决议：

1. 租户强制维度；`single` = 同一套路径钉 `default`。
2. 成员权威；平台管理员与 membership 互斥；无空串全局哨兵。
3. Hybrid：模板蓝图 + 建租户克隆；成员只挂租户角色。
4. Settings：`scope` + NULLABLE `tenant_id` + Contribution + 写 ACL + 审计 +
   DB revision；删除 `forge_params`。
5. `Global` 白名单；session 轮换；Origin。
6. 信封全链路租户；store 不接受可选租户。
7. **应用层 + RLS 同批 cutover**（OWASP/主流 Postgres SaaS 默认）。
8. 工程立场：最佳实践优先，基线不留故意技术债。

开放（不在本期）：

- 从模板显式 re-sync 到已有租户。
- 租户级菜单覆盖；成员邀请流；席位/订阅。
- DB-per-tenant；跨租户运营大屏；指标全局租户标签。
- 用户级 impersonation；平台只做审计过的租户上下文切换。
- 租户数据导出/离场保留策略；本期只有停用/删除守卫。
- 租户级限流、配额与席位计费。
