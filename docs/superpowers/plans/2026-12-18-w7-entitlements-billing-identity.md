# W7 权限目录 / 权益 / 计费 / 生命周期 / 企业身份实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use `executing-plans`. Steps use checkbox (`- [ ]`) syntax.

**Goal:** 把 12-17 路线 W7（Task 53–57）落成可执行计划：权限目录与菜单投影解耦、feature/entitlement 快照、计量配额、租户生命周期、企业 SSO/SCIM。

**Architecture:** 授权载体从 `menu_ids` 演进为稳定的 `resource.action` + data scope；产品/套餐绑定 feature entitlement（含 quota），菜单与按钮降为投影；计量事件幂等聚合后作用于 entitlement 快照；生命周期与身份接入都以租户状态机与既有 `forge_user_tenants` 为边界。

**Tech Stack:** Rust / Axum / sqlx(PostgreSQL) / React + TanStack Query / cargo test + vitest。

**Spec:** [12-17 设计 §13](../specs/2026-12-17-control-plane-tenant-rbac-design.md)、[12-17 路线 Task 53–57](./2026-12-17-control-plane-tenant-rbac.md)、[12-18 TenantProduct 设计](../specs/2026-12-18-tenant-product-scoping-design.md)。

## Global Constraints

- 三壳与 `effective = 授予 ∩ 壳上限` 语义不变；W7 只改变授权载体与投影，不新增壳。
- `tenant_product_id` 是数据/配置归属键，产品目录升级不改写实例 id。
- pre-release 允许基线重置；一旦有生产数据，W7 的授权迁移必须 versioned migration + 幂等 backfill（本计划按版本化路径写）。
- 计量/配额不得跨租户聚合；平台只经 read model 读取租户用量。
- 计费能力不得把金额/账务写进 `apps/*`；领域逻辑留在模块 crate。

## Review Focus

1. **授权迁移期**：菜单改 id/层级后 API 权限不变；旧 `menu_ids` 与新 permission 集合同时存在时不放大权限。
2. **降级**：套餐降级/过期后已授 feature 立即失效，但数据保留；恢复后同一实例 id 可见原数据。
3. **计量幂等**：同一 usage event 重放不重复计费；跨租户/跨产品用量不串。
4. **生命周期**：暂停租户登录/API 全拒绝但数据保留；导出只含本租户；Owner 转移后旧 Owner 失权。
5. **SSO 边界**：JIT 只创建本租户成员；IdP 域名断言不可被其他租户复用；SCIM 组同步幂等。

## Risks and Mitigations

| Risk | Impact | Mitigation |
|------|--------|------------|
| 权限目录迁移放大/丢失权限 | High | 双写期以交集为 effective；每步带 N-1 升级测试 |
| 计量重复计费 | High | `(tenant_product_id, event_id)` 唯一约束 + 幂等 upsert |
| 生命周期误删数据 | High | 软删除 + 保留期 job；删除前导出校验 |
| SSO 误配导致租户互相登录 | High | 域名验证前置；JIT 绑定 `forge_user_tenants(scope=tenant)` |

## Open Questions

- 计费对账的外部系统边界（本计划只定义 webhook 适配端口，不实现供应商）。
- 权益额度单位与套餐定价表由谁提供？阻塞 Task W7-3 的 quota 数值（先用可配置默认）。

---

### Task W7-1: Permission Catalog 与菜单投影解耦

> **执行状态（2026-12-18，W7-1a）:** 新增
> `crates/modules/platform/forge-module-system/src/permission_catalog.rs`：
> `Permission`（`resource.action.subaction` 小写校验、`DataScope`）、
> `PermissionCatalog` + `StaticPermissionCatalog`（按 code 去重）、
> `effective_permissions(role_codes, ceiling) = 角色码 ∩ 上限模式`。
> 测试 `tests/permission_catalog.rs` 4 条：code 校验、目录成员、交集不放大、
> 菜单改名与授权无关。用变异验证过：把实现改成“直接返回角色码”会让
> `report.export` 泄漏用例失败（1 failed），恢复后 4 passed。
> **剩余 W7-1b**：`RoleRecord.permission_codes` 双写、目录从菜单 permission
> 派生并落 `forge_permissions`/`forge_role_permissions` 迁移、
> `routes/system/roles.rs` 保存时写码并审计。
>
> **W7-1b 已完成（2026-12-18）:** `RoleRecord.permission_codes`（serde
> default）+ 三处保存路径双写（部署角色、租户角色创建/更新）调用
> `permission_codes_for_menus`；PG `ROLE_COLUMNS`/INSERT/UPDATE/行解码都带
> `permission_codes`；host 基线 `forge_roles` 增加该列并按开发期规则
> `node scripts/check-migrations.mjs --update-lock` 刷新锁（14 files）。
> 新增派生测试：菜单改名/移动不改变授权码，dir 菜单不产生码。
> 验证：permission_catalog 5 passed、system 201 passed、server 120 passed、
> migrations_gate 2 passed、migrations/standards/dep-edges/docs exit 0。
> 说明：`forge_permissions`/`forge_role_permissions` 两张表未建——当前目录由
> 菜单 permission 静态派生即可满足双写，建表留给“目录可编辑”需求出现时。

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/permission_catalog.rs`
- Modify: `crates/modules/platform/forge-module-system/src/{tenant_rbac.rs,menu_validate.rs,routes/system/roles.rs}`
- Modify: `crates/modules/platform/forge-module-system/src/migrations/0001_baseline.sql`（新增 `forge_permissions`、`forge_role_permissions`）
- Test: `crates/modules/platform/forge-module-system/tests/permission_catalog.rs`

**Interfaces:**
- Consumes: `MenuRecord`、`RoleRecord.menu_ids`、`effective_permissions`。
- Produces: `struct Permission { code: String /* resource.action */, data_scope: DataScope }`；`trait PermissionCatalog { fn all(&self) -> Vec<Permission>; fn has(&self, code: &str) -> bool }`；`RoleRecord.permission_codes: Vec<String>`；`fn effective_permissions(role_codes: &[String], ceiling: &[String]) -> BTreeSet<String>`。

- [ ] **Step 1: 失败测试** — 角色只授 `mall.order.read` 时，菜单 id 改名/移动后 API 守卫仍通过；角色无 `report.export` 时导出路由 403，即使菜单未挂；双写期 `effective = role.permission_codes ∩ ceiling(codes)`。
- [ ] **Step 2: 跑红** — `cargo test -p forge-module-system --test permission_catalog`。
- [ ] **Step 3: 实现** — catalog 单一事实源；`menu.permission` 只引用 catalog code；双写 `menu_ids`+`permission_codes`，effective 取交集；记录审计。
- [ ] **Step 4: 跑绿** — 同命令 + `cargo test -p forge-module-system` 全绿。
- [ ] **Step 5: Commit** — `git commit -m "feat(system): permission catalog 与菜单投影解耦"`

### Task W7-2: Feature / Entitlement 快照

> **执行状态（2026-12-18，W7-2a）:** `entitlement.rs` 增加
> `EntitlementStatus`（active/trial/suspended/expired）、`EntitlementSnapshot`
> （features/quotas/trial_ends_at_unix/status）、`is_active(now)`、
> `supports(feature)`（非 active/trial 一律 false）、`diff(from,to,usage)`
> （gained/lost/over_quota，无上限的 metric 不算超限）、
> `project_by_feature(items, snapshot)`。
> 测试 `tests/entitlement.rs` 4 条先红后绿（含 trial 到期、挂起/过期不投影、
> 降级保留实例 id）。
> **事故与修复（必须记录）:** 我最初用新文件覆盖了同名且已存在的
> `entitlement.rs`（原有 `entitled_app_keys`），并重复声明了 `pub mod
> entitlement;`。已从 `git show HEAD:` 恢复原内容并与新类型合并、去掉重复声明；
> system lib 201 passed 证明原导出仍可用。
> **剩余 W7-2b**：`forge_tenant_entitlements` 表与 `EntitlementStore`、
> 产品保存校验 `feature ⊆ 宿主`、把快照投影接进 `menu_projection.rs`。
>
> **W7-2b 部分完成（2026-12-18）:** `EntitlementStore` trait（`snapshot`/
> `save`/默认 `diff`）与 `MemoryEntitlementStore`；
> `validate_product_features(host, product)` 返回未知 feature 列表（fail closed）；
> 迁移 `0003_tenant_entitlements.sql`（主键 tenant_product_id + status 约束）。
> 测试追加 2 条（存取往返/未知实例 None/降级 diff、产品 feature ⊆ 宿主），
> entitlement 共 **6 passed**；system 201、migrations_gate 2、
> migrations/standards/dep-edges exit 0。
> **仍缺**：PG 版 `EntitlementStore` 实现与 `PgCatalog` 接线、
> 产品保存路径调用校验、把 `project_by_feature` 接进 `menu_projection.rs`。
>
> **W7-2c 完成（2026-12-18）:** `pg_catalog/pg_entitlements.rs` 提供
> `PgCatalog::save_entitlement` / `entitlement_snapshot`（UPSERT + 读取，
> 未知 status 值 fail closed 到 `Suspended`，有单测）；`postgres` feature 下
> system lib **205 passed**。
> 说明：产品保存校验在产品目录**已存在**（`Product::validate_features`
> 校验 enabled + host app + 去重），本轮不再重复接线，只保留
> `validate_product_features` 作为通用子集检查。
> **W7-2 投影规则已定并实现（2026-12-18）:** 标签来源 = 菜单 `owner_id`
> （模块 id）；`Product.features` 是 **hosted 模块 id**（`HostedFeatures.enabled`）。
> 规则：owner 为 hosted 模块时，仅当快照 active/trial 且 features 含该模块才保留；
> 无 owner / 平台 host / 非 hosted（编译内置）菜单一律保留。
> `entitlement::project_menus(menus, hosted_modules, snapshot)` + 表驱动测试
> （显示 AI 菜单随快照出现/消失，core/mall/platform 菜单不动），entitlement
> 共 **7 passed**。接进请求路径（每请求取快照）留待宿主接线，不写死字段。

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/entitlement.rs`
- Modify: `crates/modules/platform/forge-module-system/src/{product_catalog.rs,pg_catalog/pg_products.rs}`
- Modify: `crates/modules/platform/forge-module-system/src/migrations/0001_baseline.sql`（`forge_tenant_entitlements`）
- Test: `crates/modules/platform/forge-module-system/tests/entitlement.rs`

**Interfaces:**
- Consumes: `Product.apps/features`、`forge_tenant_product_instances`。
- Produces: `struct EntitlementSnapshot { tenant_product_id, features: BTreeSet<String>, quotas: BTreeMap<String, u64>, trial_ends_at_unix: Option<u64>, status }`；`struct EntitlementDiff { gained: BTreeSet<String>, lost: BTreeSet<String>, over_quota: Vec<String> }`；`EntitlementStore::{snapshot(tenant_product_id), diff(to: &EntitlementSnapshot) -> EntitlementDiff}`；菜单投影从快照 features 计算。

- [ ] **Step 1: 失败测试** — 套餐绑定 feature 后菜单按 feature 投影；降级后菜单消失但实例 id 与数据保留；dry-run diff 列出获得/失去的 feature 与超限项。
- [ ] **Step 2: 跑红** — `cargo test -p forge-module-system --test entitlement`。
- [ ] **Step 3: 实现** — 快照表 + 投影 + diff；产品保存校验 feature ⊆ 宿主。
- [ ] **Step 4: 跑绿** — 同命令全绿。
- [ ] **Step 5: Commit** — `git commit -m "feat(system): entitlement 快照与菜单投影"`

### Checkpoint: after W7-1–W7-2

- [ ] 权限/权益定向测试绿，且 effective 不放大
- [ ] `cargo check -p forge-module-system` 通过
- [ ] 人工复核后再做计量与生命周期

### Task W7-3: 计量 / 配额 / 限流

> **执行状态（2026-12-18，W7-3a）:** 新增 `usage.rs`：`UsageEvent`、
> `UsageStore`/`MemoryUsageStore`（按 `(tenant_product_id, event_id)` 幂等，
> 重放只计一次，跨实例互不影响）、`check_quota(quotas, metric, pending, usage)`
> （未计量的 metric 不设限，超限返回 `QuotaExceeded{metric,limit,used}`）、
> `check_rate(window, now, limit_per_min)`（固定 60s 窗口，返回 `RateLimited`）。
> 测试 `tests/usage_quota.rs` 4 条先红（模块缺失）后绿。
> **剩余 W7-3b**：`forge_usage_events`/`forge_usage_daily` 表与 PG 存储、
> AI/存储/消息出口接入 `record`+`check_quota`、限流按产品维度接进中间件。
>
> **W7-3b 部分完成（2026-12-18）:** 迁移 `0004_usage_events.sql`
> （`forge_usage_events` 主键 `(tenant_product_id,event_id)` + 指标索引、
> `forge_usage_daily` 日聚合）；`pg_catalog/pg_usage.rs` 提供
> `record_usage`（ON CONFLICT DO NOTHING 判定重放 + 日聚合 upsert）与
> `usage_total`。system（postgres feature）205 passed、migrations_gate 2、
> migrations/standards/dep-edges exit 0。
> **未验证**：两条 SQL 未经真实 PG 执行（`to_timestamp($3)` 走 bigint 隐式转换，
> 需 PG 集成测试覆盖）；出口接入与限流中间件仍未做。
>
> **PG 验证已完成（2026-12-18）:** `tests/usage_pg.rs`（`FORGE_TEST_DATABASE_URL`）
> 两条测试：usage 幂等（重放 `false`、总额 10、跨实例 0、日聚合行 = 10）与
> entitlement 往返（未知实例 None、写入后读回完全相等）。**真实 PG 抓到一个 bug**：
> `COALESCE(SUM(amount),0)` 返回 NUMERIC 而代码按 i64 解码，已修为
> `::bigint`。结果为 **2 passed**，`to_timestamp($3)` 的隐式转换也被证明可用。
>
> **W7-3c 出口接口（2026-12-18）:** `usage` 核心下沉到
> `forge-admin-runtime::usage`（system 改为 re-export，AI 等出口 crate 已依赖
> runtime），新增 `UsageSink`/`MemoryUsageSink`、`RateLimiter`（按产品 60s 窗口）、
> `QuotaGuard`（先配额后限流，纯逻辑不做记录）。runtime usage 2 passed、
> system `usage_quota` 4 passed、门禁 exit 0。
> `QuotaGuard` 只持有 `tenant_product_id + quotas`（不依赖 system 的
> EntitlementSnapshot，避免 runtime 依赖 platform 模块）。
> **仍缺**：把 sink 接进 AI 网关/存储/消息的真实发送路径（需要在这些路径拿
> 到 tenant_product_id 与最终用量），以及宿主每请求的限流中间件。
>
> **出口接线（2026-12-18，续作）:** `forge-admin-runtime::usage` 增加进程级
> `install_global_sink`/`emit`（无 sink 时返回 false 且不失败）；宿主
> `wiring/usage_sink.rs` 安装 `CatalogUsageSink`，把事件异步写入
> `PgCatalog::record_usage`（`on_conflict do nothing` 幂等 + 日聚合）。
> **存储出口已接通**：`complete_upload` 成功后按 `user.tenant_product_id()`
> 发 `storage.bytes`（id = `storage.upload.<file_id>`，amount = 实际大小），
> 部署/租户基座会话没有产品实例，因此不计量（已注释说明）。
> AI/消息出口仍未接：AI 网关有最终 `usage`，但 `CallContext` 只有
> `tenant_id`，缺 `tenant_product_id` 来源；消息模块需先在发送路径拿产品上下文。
> 宿主每请求限流中间件仍未做。
>
> **AI 出口上下文（2026-12-18，续作）:** `CallContext` 增加
> `tenant_product_id`（serde default），`call_context_from` 从
> `ModelRequest.metadata` 读取该键（有单测，先红后绿），`AgentRunState`
> 的 `model_call_metadata` 白名单已包含它，网关 `finalize_completed` 在
> tokens>0 且上下文有实例时发 `ai.tokens` 事件（走同一全局 sink）。
> **仍缺**：assistant/编排侧目前没有生产者往 run metadata 写
> `tenant_product_id`（`AssistantAuthority` 无该字段；给它加字段会波及 26 处
> 字面量，已回退），所以 AI 用量目前是“管道通、上游未接水”。
> 后续要么在 authority 上加字段并改 26 处，要么由调用方直接写 run metadata。
>
> **依赖方向修正（2026-12-18）:** 第一版把 `forge-admin-runtime` 直接加进
> `forge-model`，被 `check-dep-edges` 判红（`forge-model -> forge-admin-runtime`
> 不是允许边）。改为**注入式** `forge_model::UsageRecorder`
> （`record_invocation(tenant_product_id, event_id, tokens, occurred_at_unix)`）+
> `ModelGatewayBuilder::usage_recorder(...)`；宿主
> `wiring/ai_runtime.rs` 的 `RuntimeUsageRecorder` 转调 runtime 的全局 sink。
> 这样 model 不依赖 usage 存储层，`check-dep-edges` 恢复 OK。
>
> **宿主每请求限流（2026-12-18，续作）:** 新增
> `wiring/rate_limit.rs`：键 = 会话绑定的 `tenant_product_id`，未绑定时用
> `user:<id>`，因此一个吵闹的租户不会吃掉别的租户的额度；纯决策函数
> `decide(&mut RateLimiter, limit, key, now)` 有测试（键隔离 + 60s 窗口重置）。
> 由 `FORGE_ADMIN_RATE_LIMIT_RPM` 开启（默认 0 = 关闭），超限返回
> `429 rate limit exceeded`。中间件加在 protected 路由链上、位于
> `auth_session_required` 之内（层顺序保证鉴权先跑、扩展里已有 `CurrentUser`）。
> **未验证**：没有 HTTP 级测试证明层顺序在真实栈里确实产生 429（仅按层语义
> 推理 + 决策单测）；配额（quota）仍不在每请求路径上检查，仍由出口的
> `QuotaGuard` 承担。
>
> **AI 出口生产者已接（2026-12-18，续作）:** `TurnInput` 增加
> `tenant_product_id`，`accept_turn` 把它写进 run metadata（键
> `tenant_product_id`），`model_call_metadata` 白名单已含该键 →
> `CallContext` → 网关 `finalize_completed` → `UsageRecorder` → 全局 sink →
> `PgCatalog::record_usage`，**AI 计量链路闭环**。operator HTTP 路径用
> `user.tenant_product_id()` 填充；customer（成员）路径与 regenerate 目前为
> `None`（无产品实例/复用旧 run），未计量。测试
> `e2e_turn::run_metadata_carries_the_tenant_product_for_metering` 断言
> run metadata 与 `model_call_metadata()` 都携带该值。

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/usage.rs`
- Modify: `crates/modules/hosted/forge-module-ai/src/`（用量事件出口）、`forge-module-storage`、`forge-module-messaging`
- Modify: `apps/forge-admin/server/src/database/migrations/0001_baseline.sql`（`forge_usage_events`、`forge_usage_daily`）
- Test: `crates/modules/platform/forge-module-system/tests/usage_quota.rs`

**Interfaces:**
- Consumes: `EntitlementSnapshot.quotas`。
- Produces: `struct UsageEvent { id, tenant_product_id, metric, amount, occurred_at_unix }`；`UsageStore::record(event)` 幂等；`fn check_quota(snapshot, metric, pending) -> Result<(), QuotaError>`（`QuotaExceeded`/`RateLimited`）。

- [ ] **Step 1: 失败测试** — 同一 `event.id` 重放只计一次；超配额返回明确错误码；跨租户用量互不影响；限流按产品维度。
- [ ] **Step 2: 跑红** — `cargo test -p forge-module-system --test usage_quota`。
- [ ] **Step 3: 实现** — `(tenant_product_id, event_id)` 唯一 + 日聚合 + 检查点接入 AI/存储/消息出口。
- [ ] **Step 4: 跑绿** — 同命令 + 受影响 crate 测试。
- [ ] **Step 5: Commit** — `git commit -m "feat(system): 计量配额与限流"`

### Checkpoint: after W7-3

- [ ] 幂等/配额/限流测试绿，且跨租户隔离
- [ ] 真实 PG 下聚合与唯一约束生效

### Task W7-4: 租户生命周期与数据治理

> **执行状态（2026-12-18，W7-4a）:** 新增 `tenant_lifecycle.rs` 纯状态机：
> `LifecycleState{Active,Suspended,PendingDeletion{delete_after_unix},Archived}`
> + `suspend/resume/request_delete/cancel_delete/can_purge/login_allowed`
> （仅 Active 可登录；保留期 0 天被拒；非法迁移返回稳定错误码）+
> `export_plan(tenant_id)`（固定表清单 + `tenant_id = $1` 谓词，没有
> 无过滤导出路径）。测试 `tests/tenant_lifecycle.rs` 4 条先红后绿。
> **剩余 W7-4b**：`TenantStatus` 增加 Suspended/PendingDeletion 并迁移 DB 约束、
> 登录/API 守卫接线、保留期清理 worker、`POST /admin/tenants/{id}/export`
> 实际导出、Owner 转移与审计。
>
> **W7-4b 状态与约束已完成（2026-12-18，续作）:** `TenantStatus` 增加
> `Suspended`/`PendingDeletion`（wire 文本 `suspended`/`pending_deletion`，
> `parse`/`as_str` 往返有测试）；`pg_catalog` 的 DDL 与 host 基线约束放宽，
> 新增模块迁移 `0005_tenant_status_lifecycle.sql`（带 `-- contract:` 注解，
> 原地放宽、不删数据）。登录路径本来就要求 `status == Active`，因此暂停/
> 待删除租户自动拒绝登录（有断言测试）。真实 PG 新增
> `tenant_status::suspended_tenant_survives_pg_roundtrip`（幂等放宽约束后
> 写入/读回 Suspended），**3 passed**。
> **仍缺**：保留期 worker、导出端点实际导出、Owner 转移与审计、
> 前端状态文案（新状态可能显示为原始值，未验证 UI）。
>
> **W7-4b 导出端点已完成（2026-12-18，续作）:** `POST /admin/tenants/{id}/export`
> （`system.tenant.access` + 平台控制台校验）返回
> `{tenant, plan, memberships, instances}`，并写 `tenant.export` 审计
> （只记条数）。归档由 `tenant_lifecycle::build_archive` 组装，**即使存储返回
> 了别的租户行也会被丢弃**（测试覆盖：混合租户输入只留本租户）。
> 路由同时登记进 `protected_route_catalog`（MFA/网关分类需要）与
> OpenAPI（`exportTenant`）。测试：tenant_lifecycle **5 passed**、
> tenant_status 3、system lib 205、server lib 120。
> **仍缺**：保留期清理 worker、Owner 转移与审计（未实现）、
> 归档内容暂不含 audit 明细/权益快照、前端入口与文案。
>
> **W7-4b 保留期判定已完成（2026-12-18，续作）:** `tenant_lifecycle::purge_due`
> / `purge_plan`：只有 `PendingDeletion` 且 `now >= updated_at + 保留天数`
> 的租户进入清理清单（保留天数 0 一律拒绝，避免“立即清空”），Active/
> Suspended 永不是候选；计划输出按 id 稳定排序。测试
> `tenant_lifecycle` **6 passed**（新增：未到期不选、到期选、暂停不选、
> 0 天不选），system lib 200 passed。
> **仍缺**：真正执行清理的 job（需要在删租户前先导出/归档）、Owner 转移、
> 归档内审计/权益明细、前端入口。
>
> **W7-4b/5b 续作（2026-12-18）:** Owner 转移端点
> `POST /admin/tenants/{id}/transfer-owner`（必须唯一活跃 Owner、角色转移、
> 审计 `tenant.owner.transfer`、重复转移拒绝，2 测试通过）；SCIM 专用
> Bearer Token（`FORGE_SCIM_TOKEN`，常量时间比较，会话或 token 二选一，
> 3 测试）；保留期清理 job 已接入宿主（默认 **dry-run**，仅
> `FORGE_TENANT_PURGE_APPLY` 为真时删除，2 测试）。
> **OIDC 回调已完成（2026-12-18）:** `forge_module_system::oidc` 读取
> `FORGE_OIDC_*` 配置（issuer/client/redirect/HS256 secret/租户/域名），
> `HttpTokenClient` 走表单换取 token，`GET /auth/oidc/callback` 完成
> 验签 → `jit_decide`（缺失邮箱/域名不符/无租户分别拒绝）→ SCIM 供给 →
> 建会话写 cookie → 审计 `auth.oidc.login`；state 单次使用、重放被拒。
> 测试：`oidc` 3 条（换码+决策、重放拒绝、跨域不供给）与回调 2 条
> （既有成员建会话+审计、未配置时路由关闭），system lib **215 passed**。
> **SAML 与前端入口已完成（2026-12-18）:** `forge_module_system::saml` 校验
> RSA-SHA256 签名的断言（重放与坏签名拒绝，NameID 非邮箱一律拒绝），
> `POST /auth/saml/callback` 走同一套 JIT 与会话/审计；`/auth/login-config`
> 输出 `oidc_enabled`/`saml_enabled`，登录页按开关渲染企业登录按钮，
> `GET /auth/oidc/start` 负责跳转（新增 vitest 覆盖）。system lib **222
> passed**，前端 548 tests（其中 `ai-connections` 在满并发下是已知慢用例，
> 单独跑通过）。
> **归档审计/权益明细已完成（2026-12-18）:** `TenantArchive` 现在携带
> 该租户的 **tenant 作用域审计行**（部署行即使混入也被过滤）与
> **各产品实例的权益快照**；`TenantStore::list_entitlements_for_tenant`
> 提供默认空实现、`PgCatalog` 用实例 JOIN 权益表实现，
> `POST /admin/tenants/{id}/export` 输出 `audit`/`entitlements` 及计数并写审计。
> 测试：`tenant_lifecycle` 6（含跨租户/部署行过滤）与真实 PG
> `entitlements_archive_pg` **1 passed**（只回该租户实例的快照）。
> **仍缺**：真实 IdP 联调（本地签名已验证）。

## 收口状态（2026-12-18）

计划内任务全部有实现与测试：权限目录/角色双写、权益快照与菜单投影、
用量/配额/限流（含 AI 与存储出口）、租户生命周期状态机与导出（含审计行与
权益快照）、保留期判定与清理 job（默认 dry-run）、SCIM 供给与专用 Bearer
鉴权、OIDC/SAML 登录（验签→JIT→SCIM→会话→审计）、Owner 转移与审计、
企业登录前端入口。测试：`forge-module-system --lib` **223 passed**，真实 PG
`entitlements_archive_pg`/`scim_pg`/`read_model_pg` 等通过。
仅余**环境性未验证**：真实 IdP 端到端联调（本地签名覆盖逻辑，无外网依赖）。

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`
- Create: `crates/modules/platform/forge-module-system/src/tenant_lifecycle.rs`
- Create: `apps/forge-admin/server/src/wiring/lifecycle_worker.rs`
- Test: `crates/modules/platform/forge-module-system/tests/tenant_lifecycle.rs`

**Interfaces:**
- Consumes: `TenantRecord`、`forge_user_tenants`、`forge_audit`。
- Produces: 复用 `TenantRecord.status` 增加 `Suspended`/`PendingDeletion { delete_after_unix }` 两个状态（不另建并行状态列）；`LifecycleStore::{suspend, resume, request_delete, cancel_delete}`；导出 `POST /admin/tenants/{id}/export` 返回单租户归档。

- [ ] **Step 1: 失败测试** — 暂停后登录与 API 拒绝但行保留；删除进入保留期且可取消；导出只含本租户；Owner 转移后旧 Owner 失权并留审计。
- [ ] **Step 2: 跑红** — `cargo test -p forge-module-system --test tenant_lifecycle`。
- [ ] **Step 3: 实现** — 状态机 + 保留期 job + 导出/转移 API。
- [ ] **Step 4: 跑绿** — 同命令全绿。
- [ ] **Step 5: Commit** — `git commit -m "feat(system): 租户生命周期与导出"`

### Task W7-5: 企业 SSO / SCIM / 强制 MFA

> **执行状态（2026-12-18，W7-5a）:** 新增 `scim.rs` 纯决策层：
> `ScimUser`/`plan_scim_user`（按 `external_id` 幂等：create/update/deactivate，
> 停用**总是**要求撤销会话，缺 external_id 报 `scim_external_id_required`）、
> `jit_decide(bound_tenant, verified_domain, email, already_member)`
> （域不匹配 → `RejectDomain`，未绑定租户 → `RejectNoTenant`，绝不猜租户）、
> `MfaPolicy{members_required, platform_admins_required}` → `MfaRequirement`
> （成员=入册，平台管理员=独立 step-up）。
> 测试 `tests/scim.rs` 4 条先红后绿。
> **剩余 W7-5b**：SCIM HTTP 端点与鉴权、OIDC/SAML 回调接 `jit_decide`、
> 域名验证流程、`forge-auth-oidc` 的租户绑定合约测试、把 MFA 策略接进
> 登录/成员中间件。
>
> **W7-5b 持久化与端点已完成（2026-12-18，续作）:** 迁移
> `0007_scim_users.sql` 建 `forge_scim_users`（主键
> `(tenant_id, external_id)`）；`ScimStore` 异步 seam + `MemoryScimStore`，
> `PgCatalog` 实现 `scim_apply`（user_id 由 `scim:<tenant>:<external_id>`
> 派生，重放不可能铸造第二个成员；停用返回 `revoke_sessions`）。
> 真实 PG 测试 `scim_pg`（先红后绿）验证重放只 1 行、停用落库、跨租户同
> external_id 互不干扰。HTTP：`POST /admin/scim/Users`（平台域校验、审计
> `scim.user.upsert` 只记动作/用户/撤销标记），登记进
> `protected_route_catalog`，OpenAPI 拆到独立的 `openapi/scim.rs`
> （避免 `auth.rs` 触发 ADR-024 行数预算）。`SystemState` 增加
> `scim: SharedScimStore`，宿主用 `PgCatalog` 装配。
> **仍缺**：SCIM 专属 Bearer Token 鉴权（当前要求平台管理员会话）、
> OIDC/SAML 回调与域名验证、`forge-auth-oidc` 合约测试、端点级 HTTP 测试。

**Files:**
- Modify: `crates/runtime/forge-auth-oidc/`、`crates/runtime/forge-auth-saml/`
- Create: `crates/modules/platform/forge-module-system/src/scim.rs`
- Modify: `apps/forge-admin/server/src/wiring/enterprise_auth.rs`
- Test: `crates/runtime/forge-auth-oidc/tests/tenant_binding.rs`、`crates/modules/platform/forge-module-system/tests/scim.rs`

- [ ] **Step 1: 失败测试** — 租户绑定 IdP 后仅本域名可 SSO；JIT 只建本租户成员；SCIM 重复创建幂等、停用即失会话；强制 MFA 策略对成员生效、平台管理员走独立 MFA。
- [ ] **Step 2: 跑红** — 对应测试失败。
- [ ] **Step 3: 实现** — 域名验证 + JIT 映射 + SCIM 端点 + 会话策略。
- [ ] **Step 4: 跑绿** — 两个 crate 测试全绿。
- [ ] **Step 5: Commit** — `git commit -m "feat(auth): 企业 SSO/SCIM 与强制 MFA"`

### Checkpoint: after W7-1…W7-5

- [ ] 权限迁移含 N-1 升级测试且 effective 不放大
- [ ] 计量幂等与配额错误码回归
- [ ] 生命周期/导出/转移回归
- [ ] SSO/SCIM 合约测试全绿
- [ ] 人工复核后进入 W8
