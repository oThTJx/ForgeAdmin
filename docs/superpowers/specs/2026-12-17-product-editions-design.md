# 产品发行版（SKU）与平台控制面编译期切分设计

**Status:** Approved
**Date:** 2026-12-17
**Owner:** Admin runtime / Compose / Frontend
**Relates:** [ADR-021](../../ADR/021-module-bundle-profile.md)（Module/Bundle/Profile）、[ADR-025](../../ADR/025-rust-native-runtime-boundaries.md)（单 host、Axum 单一路由树）、[ADR-030](../../ADR/030-module-kind-and-app-scope.md)（ModuleKind 与应用作用域）、[ADR-031](../../ADR/031-foundational-multi-tenancy.md)（多租户地基）
**Scope:** 仅为后续「产品私有化交付」打基础。本次不实现独立域名、不交付首个私有化产品、不做进程级拆分。

## 0. 背景

现状是「平台全量 + 运行期裁剪」：

- 后端唯一产品 host `forge-admin`，模块按 Cargo feature 编译期裁剪，但 `system / settings / task / storage / messaging / integrations` 六个模块 `feature = ""` 恒链接；平台控制面（产品/租户/应用/菜单管理）与运行内核同住在 `forge-module-system`。
- 前端页面用 `import.meta.glob("../modules/**/meta.ts")` 全量发现，`active-keys.ts` 只在运行期过滤渲染；实测 dist 含租户管理页与商城页等全部模块 chunk（`generate-admin-spec.mjs` 中「never bundled」注释与实现不符）。

后续业务形态确认为「不同产品反复私有化交付」。要求交付物是**产品发行版**：只含运行内核与该产品模块，不含平台控制面；裁剪判据是**编译期缺席**，不是运行期隐藏。

## 1. 形态评估结论

| 候选形态 | 结论 |
|---|---|
| 每客户一套定制构建（自由 feature 组合） | **否定**。构建矩阵/测试矩阵失控、补丁同步不可控，非主流实践 |
| 少量稳定发行版（SKU）+ 固定模块清单 | **采用**。对照 Odoo CE/EE、GitLab CE/EE、Discourse：edition 数量少且稳定，边界由模块清单固定 |
| 同一 admin 二进制 + 单产品配置（不裁代码） | 对「同产品反复私有化」部分成立，但交付物仍含平台控制面代码与 API，不满足最小性；保留为 SaaS 形态 |
| 进程级拆分（微服务） | 不在本设计范围；违背 ADR-025 单一路由树方向 |

两个边界修正（相对直觉理解）：

1. **「产品、租户不打包」的准确含义是「管理面不打包，地基保留」**。租户是 RLS 的持久化维度（ADR-031，单租户部署也用 `default` 租户）；产品是角色/菜单/会话绑定的地基（角色产品化）。二者的数据模型、绑定与授权机制必须随发行版走；裁掉的是产品/租户/应用/菜单管理控制台。
2. **运维面归属 Kernel，可见性由 SKU 的菜单与角色控制**。现有 `platform_only_menus`（禁止租户角色授予平台菜单）在本阶段**保持不变**；私有化部署的客户管理员是 platform（部署）域身份（见 §7），因此支付/短信/AI 连接等运维面对其可授予，不需要放宽该校验清单，也不需要按 edition 拆分该清单。

## 2. 概念定义

**SKU（发行版）= Profile，不新增名词**。一个 SKU 就是 `apps/forge-admin/profile.<sku>.toml`（`name` / `kind` / `bundles` / `modules`）加一段 `[compile] features`（该 SKU 的 Cargo feature 集，显式列举，不依赖 `default`）。Profile 同时是运行期权威与编制期权威——单一文件、无双源漂移；`default` 只服务本地开发。

| 归属 | 内容 |
|---|---|
| **Kernel（运行内核，恒在）** | 登录/会话/MFA、RBAC（用户/角色/部门/字典）、菜单解析与投影、设置、任务、存储、消息、集成；租户与产品的**数据模型、绑定、entitlement、role_product** |
| **Console（平台控制面，仅 platform SKU）** | 产品管理、租户管理、菜单管理（`system.products / system.tenants / system.menus` 路由 + 菜单种子 + 前端页面）；应用目录「页面」随 `system.apps` 菜单种子进 console，但只读的 `/admin/app-catalog` 后端路由归 host |
| **Product modules（按 SKU 的 bundles）** | `crm / mall / cms / distribution / payment / ai / member` 等 |

首批两个 SKU：

- **platform**：现有 `profile.toml`（base + admin + commerce bundles），`[compile]` 含 console 与全部产品线。
- **commerce**（试点）：`profile.commerce.toml`（base + commerce + payments bundles），无 console，单产品种子（`commerce.suite`）。

新增 SKU = 新增一个 profile 文件并为其登记 feature 集，不改代码、不引入新名词。

运行时运维面（`monitor.*`、`ops.*`、`system.infra.*` 配置页：支付/短信/邮件/AI 连接等）**留在 Kernel 的模块内**，其可见性由 SKU 的产品菜单与角色授权控制；`platform_only_menus` 校验保持现状（见形态评估第 2 条）。

## 3. 目标架构

### 3.1 后端：控制面为 system 内的 feature 门控子域

控制面不新建模块 crate。ADR-023 规定「模块间编译期依赖只走 `-api`，实现 crate 永不被其他模块导入」，`check-dep-edges` 强制该规则；而产品/租户/菜单管理是 system 自身管理域，其 handler 消费 system 的 10 个内部 store trait（`CatalogStore = RoleStore + MenuStore + DeptStore + TenantStore + ProductStore + DictionaryStore + ConfigStore + LoginLogStore + DashboardStore + MembershipStore`）与 `tenant_provision` / `app_catalog` / `role_product` 等内部实现（合计约 3.8k 行），把它们抽进 `forge-module-system-api` 会污染契约面。因此采用与仓库规则兼容的机制：

- `forge-module-system` 增加 Cargo feature `platform-console`；host feature `module-console = ["forge-module-system/platform-console"]`（默认 features 含它，进入 platform SKU 的 `[compile].features`）。
- 门控点（全部 `#[cfg(feature = "platform-console")]`，仅此五处）：
  1. `routes/mod.rs`：`protected_route_catalog()` 与 `protected_routes()` 中产品/租户/产品目录/菜单管理端路由的注册；
  2. `lib.rs`：`ADMIN_ROUTE_PREFIXES` 只保留 Kernel 前缀，控制面 scope 前缀改由 `console_route_prefixes()` 提供（feature 关闭时返回空 `&'static [&'static str]` 切片）；
  3. `lib.rs`：`default_menu_seeds()` 中 `system.products / system.tenants / system.apps / system.menus` 种子与对应按钮种子；
  4. `lib.rs`：`system_permission_codes()` 中上述按钮的权限码；
  5. `lib.rs`：`system_audit_resources()` 中控制面 `AdminResourceSpec`（`system.tenants`、`system.menus`）的挂载。
- **Kernel 保留**：登录/会话、身份域、RBAC、菜单解析、`routes/apps.rs` 的会话产品绑定（`/admin/products/mine`、`/admin/session/product`）、`routes/auth.rs` 的 `resolve_login_tenant_binding`、`/admin/menus/tree` 等运行必需处理器无条件编译。
- **无迁移、无 crate 移动、无状态拆分**：产品/租户/菜单表属于 Kernel 地基，随 system 迁移发布；handler 留在原文件；不引入 `ConsoleState`/`FromRef`；host `route_mount.rs` 不改。
- **URL、resource id、权限码、菜单 id 全部不变**（与「模块拆分不改 URL/id」原则一致）。
- **路由归属单一来源**：scope 归属只经模块 `AdminRouteScopeContribution`；host `GLOBAL_ADMIN_PREFIXES`（`/admin/products`、`/admin/menus` 等全局豁免，属 host 政策）不得为迁就门控而改动。
- **决策依据（为何不是独立模块 crate）**：仓库 Module 体系是变更边界的一等公民（ADR-021/030），但 ADR-023 的契约冻结优先：跨模块依赖必须经 `-api`；控制面是 system 自己表/域的后台界面，强行跨 crate 需要把内部 store 契约化，收益不抵契约面膨胀。feature 门控子域同样满足「编译期缺席」的最小性目标。
- **刻意不做的（避免过度复杂）**：不拆库、不删 `tenant_id`、不做租户数据清理；不做 per-customer feature 组合；不新增发行版配置文件或第六个名词（SKU 就是 Profile）；不做独立 console crate；域名能力不进本次。

`forge-module-system` 保留：登录/会话、身份域、RBAC、菜单解析、`resolve_login_tenant_binding`、`apps.rs` 的会话产品绑定（`/admin/products/mine`、`/admin/session/product`）等运行必需处理器；管理端 handler（`routes/tenants.rs`、`routes/products.rs`、`routes/system/menus.rs` 管理端）原位保留，仅其路由/种子/权限码注册按 `platform-console` 门控。

### 3.2 后端：SKU 配置（Profile `[compile]`）与 fail-closed

- **不新增配置文件**：SKU 的 Cargo feature 集写在该 SKU 的 profile 文件里，Profile 同时是运行期与编制期权威（单一来源，无双源漂移）：

```toml
# apps/forge-admin/profile.commerce.toml
name = "commerce"
kind = "admin"
bundles = ["base", "commerce", "payments"]

# payment requires the payer.auth seam; member provides it (bundles unchanged).
[[modules]]
id = "member"
module = "forge.module.member"
enable = true

[compile]
# 恒链接模块（modules.toml 中 feature = ""，如 system/task/storage）不列，始终编入。
# [compile].features 必须覆盖 bundles/modules 启用的非恒链接模块（含 payment、member）。
features = [
  "profile-health", "profile-worker",
  "module-mall", "module-cms", "module-distribution",
  "module-payment", "payment-wechat", "payment-alipay",
  "member",
]
```

- `apps/forge-admin/profile.toml`（platform SKU）的 `[compile].features` 列全量：console + 全部产品线模块。
- `ResolvedProfile` 增加 `compile_features: Vec<String>` 与 `compile_declared: bool`；`validate_profile` 在启动时 fail closed：声明了 `[compile]` 的 profile 必须与二进制双向一致——`[compile]` 声明 `module-console` 但二进制未编译该 feature → 拒绝启动；`[compile]` 省略 `module-console` 但二进制编译了它 → 同样拒绝启动。未声明 `[compile]` 的旧 profile（api-minimal / worker / assistant）保持单向校验不变。方向：**Profile 是权威，feature 只裁剪二进制**（编译了但 profile 未启用的模块仅不激活）。
- 同一 profile 内部一致性：`[compile].features` 必须覆盖 `bundles`/`modules` 启用模块的 feature（恒链接模块除外）。编制期由 `scripts/build-profile.mjs --check <profile>` 校验（读 `modules.toml` 的模块 → feature 映射），缺失即构建失败；运行期 `require_feature` 兜底。
- 构建入口 `scripts/build-profile.mjs`：读 profile 的 `[compile].features`，驱动 `cargo build --no-default-features --features <列表>`、`export-admin-schema`（同一 feature 集）与前端构建，保证后端 feature 与前端打包清单同源。新增 SKU 只需新增一个 profile 文件，不新增名词、不改代码。

### 3.3 前端：构建期页面清单

生成链路（单向）：`SKU 构建的二进制 → export-admin-schema（该 feature 集合，并导出 compiled_modules / compiled_features SKU 信号） → generate-admin-spec.mjs → spec/active-keys.ts + runtime/bundled-pages.ts → vite build`。

生成器 fail-fast：每个 `modules/**/meta.ts` 必须被解析出 `key`（字面量），任何一个缺失即构建失败，防止页面静默掉出打包清单。active keys 由导出 schema 的资源/槽与 SKU 编译信号（`compiled_modules` / `compiled_features`）共同推导：模块/控制面拥有的 shell 页面只在该 SKU 编译对应模块/feature 时激活。

- `generate-admin-spec.mjs` 增加一步：扫描 `src/modules/**/meta.ts` 提取 `key → 文件路径`，与 active keys 求交，输出 `src/runtime/bundled-pages.ts`：

```ts
import type { PageMeta } from "@/core/page-meta";
import systemUsers from "../modules/system/users/meta";
// ...（只包含 active keys 对应的 meta）

export const BUNDLED_PAGES: Record<string, PageMeta> = {
  "system.users": systemUsers,
  // ...
};
```

- `runtime/registry.ts` 删除 `import.meta.glob`，改为从 `BUNDLED_PAGES` 构建。未激活页面的 `meta.ts` 不被任何模块引用，其 lazy `page` chunk 随之不进入依赖图 —— **这就是构建期裁剪**。`runtime/bundled-pages.ts` 是生成清单，与 `runtime/registry.ts` 一起是 runtime 层可见页面模块的两个窗口（`spec/` 契约层不得反向依赖）。
- 页面文件按归属重排：`modules/system/{tenants,products,apps,menus}` 移至 `modules/console/`（component_key 不变，仅目录与 import 路径变化）。
- 修正 `generate-admin-spec.mjs` 中「unreferenced page modules are never bundled」的错误注释，使其描述与实现一致。

## 4. 最小性判据（验收定义）

一个非平台 edition（如 commerce）的构建产物必须同时满足：

| 层 | 判据 | 验证 |
|---|---|---|
| 后端编译期缺席 | `platform-console` 关闭时无产品/租户/产品目录/菜单管理端路由，无对应菜单种子与权限码 | `strip_matrix` 测试 |
| 后端路由 | `/admin/tenants`、`/admin/product-catalog`、`/admin/menus`（管理端）及控制面 AdminResource 挂载 `/admin/system.tenants`、`/admin/system.menus` 不在 route catalog；host 只读目录 `/admin/app-catalog` 始终存在；`/admin/products/mine`、`/admin/session/product`、`/admin/menus/tree` 属内核，始终存在 | route catalog 快照断言 |
| 菜单种子 | 无 `system.tenants / system.products / system.apps / system.menus` 种子 | 菜单种子快照断言 |
| 前端 keys | `active-keys.ts` 不含上述 key | 生成产物断言 |
| 前端 chunk | `bundled-pages.ts` 不含 `modules/console/**` meta 导入、dist 无 console 页面 chunk | `check-admin-frontends.mjs` 断言（manifest/dependency graph） |
| 运行时 | platform console 的 API 请求返回 404（路由不存在，而非 403 隐藏） | 集成测试 |
| 地基 | 登录、会话产品绑定、租户 `default` 绑定、RBAC、菜单解析正常 | 现有测试套件在非平台 edition feature 集合下全绿 |

## 5. 边界纪律（本次一并固化）

0. **裁剪边界准则（核心）**：SKU 只裁「管理面」——控制台的路由、菜单种子、前端页面与资源页；**不裁「机制与数据模型」**——租户/产品/身份域/RBAC/会话/菜单解析/RLS 及其列。单租户、单产品部署**不追求把租户或产品彻底去掉**：数据模型、绑定、切换器/选择页代码、运维面（monitor/ops/AI/支付配置）全部保留，单租户/单产品下自然不触发或只读。无法干净细分的功能保留，运行期由菜单与授权约束；不为「彻底干净」做额外裁剪工作。
1. 新增**平台控制面**功能（产品/租户/应用/菜单管理类）必须在 `forge-module-system` 的 `platform-console` feature 下编写/门控；禁止往无 feature 门控的恒链接部分添加管理端路由或菜单。
2. 新增功能必须能回答归属：Kernel / Console / Product module。新增 bundle/SKU 属于产品决策：SKU 必须登记 profile 的 `[compile]` 并纳入 strip matrix。
3. 前端新页面必须经 `generate-admin-spec.mjs` 的清单产出路径接入；禁止恢复 `import.meta.glob` 全量发现或任何依赖「运行时看到全部页面」的代码。
4. SKU 数量受控：新增 SKU 是一次架构评审（ADR 修订），不是每次交付的配置项。

## 6. 非目标

- 独立域名 / 租户入口解析（部署期能力，届时新增入口层设计，不动本设计）。
- 每客户定制构建、per-customer feature 组合。
- 模块进程拆分、微服务化。
- 多前端 shell（保持 app → layout → ui → runtime → core → spec 单壳）。
- 改动任何已发布 URL、resource id、权限码、菜单 id。

## 7. 兼容性

- 现有 admin 部署 = platform SKU，行为与 URL 完全不变；老数据库无需重建（菜单/产品/租户表未迁移，种子 id 未变）。
- `module-console` 进入 default features，现有 `cargo build` 默认产物等价于今天。
- 非平台 edition（如 commerce）需要显式 `--no-default-features --features <profile [compile] 列表>` 构建，strip matrix 覆盖。

**私有化 edition 的部署身份模型（闭环）**：私有化为 `FORGE_TENANT_MODE=single`（所有会话绑 `default` 租户），客户管理员是**部署（platform）域管理员**（`is_super_admin` 或 deployment 角色），tenant 域不上场。因此：

- `platform_only_menus`（禁止租户角色授予平台菜单）的语义与私有化不冲突——私有化管理员的身份在 platform 域。
- 私有化产品视图里的运维面（支付/短信/AI 连接等配置页）由该客户管理员经 platform 域授权使用；它们的可见性由该 edition 的产品菜单与角色授权决定，无需放宽 `platform_only_menus`。

## 8. 风险与权衡

| 风险 | 处理 |
|---|---|
| 控制面留在 system 内（非独立 crate）被误认为「没拆」 | 门控集中在五处注册点（路由/前缀/种子/权限码/AdminResource 规格）；strip matrix 断言产品构建编译期缺席；ADR-034 记录 ADR-023 约束下的取舍 |
| 前端清单生成与 schema 漂移 | `check-admin-frontends.mjs` 校验 `bundled-pages.ts` 的 key 集 == `active-keys.ts` 的 key 集，且 checksum 跟随 schema；active keys 由导出的 SKU 编译信号驱动 |
| 菜单/路由迁移导致存量部署回归 | URL/菜单 id/权限码不变；种子同步按 id 幂等；platform SKU 全量回归测试 |
| edition 数量膨胀 | 纪律 §5.4：新增 edition 需评审 |

## 9. 实施批次

见实施计划：[2026-12-17-product-editions.md](../plans/2026-12-17-product-editions.md)。批次：W0 机制基础（profile compile 配置/console 骨架）→ W1 控制面迁移 → W2 前端构建裁剪 → W3 验证门禁 → W4 commerce edition 试点。
