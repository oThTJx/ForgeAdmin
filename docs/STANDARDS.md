---
audience: developer
status: active
title: Forge standards（AI + 人类共用）
---

# Forge standards（AI + 人类共用）

目标：用**可执行的约定**约束实现质量。业务 CRUD 由 AI 按本规范生成即可，不以代码生成器/向导作为主路径。

**本文件只写不变量与判据。** 像素、宽度、枚举清单等易变事实由代码单一来源承担（如 `DIALOG_WIDTHS`、`page-archetypes.ts`、菜单 registry）；只描述单次事故的例外写入 ADR 或回归测试，不写入标准。

权威入口：本文件 · [`AGENTS.md`](../AGENTS.md) · [`.cursor/rules/forge-standards.mdc`](../.cursor/rules/forge-standards.mdc) · [`ADR-021`](ADR/021-module-bundle-profile.md) · [`ADR-022`](ADR/022-contribution-contract-metadata.md)

**裁决优先级**：本文件 > ADR-021 / ADR-022 > `AGENTS.md` / Cursor rules（后两者必须是本文件的压缩投影，不得另立第二套协议）。依赖层权威：[`PLATFORM-CONTRACTS.md`](PLATFORM-CONTRACTS.md)（禁止并行 `FOUNDATION.md` / `LAYER-CONTRACTS.md`）。

---

## 0. 词汇（唯一）

| 词 | 含义 |
|----|------|
| **Module** | `crates/modules/<kind>/forge-module-*`（`<kind>` ∈ platform/app/hosted/internal），实现 `Module`，id = `forge.module.*` |
| **Bundle** | `bundles/*.bundle.toml`，有序 Module 行；同 `id` 后写覆盖（patch-by-id） |
| **Profile** | `apps/<name>/profile.toml` + **薄**宿主进程 |
| **Seam** | `ModuleDescriptor.provides` / `requires`；驱动 preflight **与**激活拓扑 |
| **Contribution** | 模块在 `register` 写入的类型化合并槽（菜单/权限/路由/资源/迁移/Job/…） |

禁止并行世界观：`Extension*` / `plugin` 包树 / `capabilities/` / 根 `packages/admin-*`。

> **对外叙事 vs 对内词汇**：代码、目录与结构文档只使用上面的五个词；
> README/营销文案可以说“类型化契约、编译期裁剪、fail-closed、单二进制”，
> 但不得据此新增结构名词，也不得把 Capability/Hook/Projection 升格为第六个顶层词。

> **Capability 契约元数据（ADR-022）**：Capability = Contribution 携带的可调用
> Command/Query/Event **从属**契约元数据（非第六顶层词、非 Seam、不复活
> `crates/capabilities/`）。Projection（HTTP/Admin/CLI/Agent Tool）引用 Capability；
> Tool ∈ ProjectionKind。现有 Router/Job/Migration/AdminResource/Provider 槽在未挂
> Capability 元数据时仍有效。一致性清单见 ADR-022。

> **ModuleKind（ADR-030）**：`Platform` / `App` / `Hosted` / `Internal` 是
> `ModuleDescriptor` 上的**从属**产品身份元数据（同 ADR-022 对 Capability 的处理），
> **不是**第六个顶层词。`Hosted` kind **不**复活根/`crates`/`apps` 的 `plugins/`
> 树或 `forge-plugin-*` 包名；组合单位仍是 Module / Bundle / Profile。

---

## 1. 仓库所有权

| 放这里 | 放什么 |
|--------|--------|
| `crates/` | 框架：kernel / contracts / runtime / adapters / compose / umbrella / tools |
| `crates/modules/<kind>/forge-module-*` | 全部一等 Module；`<kind>` 必须等于 `ModuleDescriptor.module_kind`；权威清单见根 `modules.toml`（核心 system/task/storage/messaging/integrations/payment；样板 crm/member；产品 mall/cms/distribution；profile health/worker；可选 Proof tracer case-analysis） |
| `crates/compose/forge-compose` | Bundle / Profile resolve + seam preflight |
| `bundles/` | 仅 TOML（无平行业务代码） |
| `crates/runtime/*` + `crates/adapters/*` | 能力行为与驱动；**不**放产品 Profile 组装 |
| `apps/forge-admin/` | **Admin Profile**：`server` + `web` + `profile.toml`；**唯一**产品宿主二进制 |
| `apps/api-minimal/`、`apps/worker/` | **仅** `profile.toml`（+ 可选本地配置）；由同一 `forge-admin` 二进制以 `--profile` / `--role` 启动，**不是**独立 host crate |
| `apps/forge-admin/web` | 产品唯一前端：`app → layout → ui → runtime → core → spec`；页面在 `src/modules` |
| `examples/` | 能力切片，不是产品 |
| `docs/archive/` | 历史研究，不指导现行实现 |

**命名**

- Module **路径** = `crates/modules/<kind>/forge-module-<name>/`（`<kind>` ∈ {platform,app,hosted,internal}，等于 `module_kind`）；**Cargo 包名** = **叶子目录名** = `forge-module-<name>`；**Module id** = `forge.module.<name>`。
- 合同 crate `forge-module-<name>-api` 与 impl 同 `<kind>` 目录。禁止在 `crates/modules/` 根下直接放置 `forge-module-*`；禁止包名 `forge-app-*` / `forge-hosted-*` / `forge-platform-*` / `forge-plugin-*` / `forge-extension-*`。
- 前端 `apps/forge-admin/web/src/modules` 是产品页面域，不是 Forge Module 树。
- 产品宿主包名保持 `forge-admin-server`（bin `forge-admin`）；Admin 运行时 crate 保持 `forge-admin-runtime`（能力运行时，不是 Module）。

**禁边**

- `crates/**` 不得依赖 `apps/**`
- 根 `plugins/`、`crates/plugins/`、`apps/*/plugins/`、`crates/capabilities/`、`crates/extensions/`、`apps/*/extensions/` **禁止存在**
- 禁止 `forge-extension-*` / `ExtensionHost` / `Extension` trait / `forge-plugin-*` 回潮
- 根目录不得存在 `packages/`；禁止多套 `web-*` 壳与 `@forge/admin-*` workspace 包
- 核心 Module（system/task/storage）**不得**依赖样板业务 Module（crm）或生态 Module（distribution/mall/case-analysis）
- **Platform ↛ App/Hosted**（Cargo 与 descriptor；门禁读 `export-module-catalog`，见 ADR-030 R5）

**租户维度（ADR-031）**：每个 App 在持久化边界用 `ModuleContext.tenant` /
`RecordScope` 隔离数据。`single` 模式钉死 `default` 租户，**同一套** schema/代码路径；
模式只改变解析，不增减列。租户所有权必须双层落地：应用 SQL 过滤 + Postgres
RLS（`FORCE ROW LEVEL SECURITY`，按 per-tenant pool 的 `app.tenant_id`/`app.platform`
GUC 判定）；新增含 `tenant_id` 的表必须被 RLS 安装器分类，否则启动 fail closed。
跨租户基础设施（outbox relay、scheduler、job claim）显式 `Global`，handler/请求
回到租户上下文。详见 [ADR-031](ADR/031-foundational-multi-tenancy.md) 与
[`ops/MULTI-TENANCY.md`](ops/MULTI-TENANCY.md)。

**ModuleKind 规则摘要（ADR-030 R1–R8）**

| # | 规则 |
|---|------|
| R1 | Hosted 必须有 `hosts`；其它 kind 禁止 `hosts`；host 不得是自身 |
| R2 | 启用的 Hosted 至少有一个启用的 host |
| R3 | Hosted 的 `hosts` 不得包含另一个 Hosted（host 须为启用的 App/Platform）；链与环因此不存在 |
| R4 | App↛Hosted（含 Hosted `-api`）：Cargo 禁边，由 `check-dep-edges.ps1` 强制 |
| R5 | Platform 不得依赖 App/Hosted |
| R6 | App→Platform / App→App 允许；Platform 不得作为 App/Hosted 的 required 依赖目标 |
| R7 | Internal 不进应用目录、不可授予为应用 |
| R8 | Hosted 菜单是 capability 自有面：`app_key = None`，可顶层，也可挂在任一 host 应用菜单下；父子一致＝同一 app、Hosted 侧声明对方 app 为 host、或两个 Hosted 共享 host；`surface=control` 的 Hosted 菜单须有平台 host |

权威细节：[ADR-030](ADR/030-module-kind-and-app-scope.md)。kind/`hosts` **只**在
`Module::descriptor`；工具经 `export-module-catalog` 读取，禁止 `modules.toml` 镜像。

**门禁**：`scripts/check-dep-edges.ps1` · `scripts/check-standards.ps1` · `scripts/check-registry-matrix.ps1` · `node scripts/check-modules.mjs` · `node scripts/check-admin-frontends.mjs` · `scripts/check-frontend-isolation.ps1`

---

## 2. Module / Bundle / Profile / Seam

### 2.1 Module

1. 实现 `forge_kernel::module::Module`；id 为 `forge.module.<name>`。
2. **只**通过 `register(&mut ModuleRegistrar)` 写入 Contribution；**禁止**供 host 拼装的公开旁路：
   `menu_seeds` / `permission_codes` / `audit_resources` / `default_menu_seeds`。
   两类允许的例外：返回 `RouterContribution` / `PublicRouterContribution` 的路由 helper（host 在服务就绪后挂载类型化
   Axum 树）、以及不带 host 状态且只返回静态元数据的只读 catalog 访问器（如 `system_permission_codes`）。
3. `ModuleDescriptor` 必须声明 Seam：`provides` / `requires`（可另加 `depends_on`）。
4. Module 合规模块：`forge-conformance::assert_module_conformance`（Kernel topo +
   Compose `preflight_seams`）。Seam 环、缺失 Seam、未声明的 `JobHandlerContribution`
   （无 `jobs.*` provide）、shutdown 超时均 fail closed；禁止另写描述符解析器。
5. 菜单：`owner_id` = 模块 id；`component_key` + `title_i18n` 必填。
6. 需要 CRUD 时：在模块内用注入的 `Executor` 构造 provider，贡献 `AdminResourceContribution` + `ResourceProviderContribution`（可选 `bind_named`）；**禁止** host 先 `register(spec, provider)` 再丢弃 Contribution。

### 2.2 激活序（Seam 真驱动）

`ModuleApp` / `ModuleRegistry` 拓扑边来自：

1. 显式 `depends_on`
2. Seam：`requires` → 同集合内 `provides` 提供者（缺 seam → `MissingSeam`，禁止静默跳过）

Bundle **行序不决定**激活序。Compose `preflight_seams` 与 runtime topo **共用**同一套 descriptor 语义。

### 2.3 Catalog 单源

Profile host 的 `catalog::describe(module_id)` **必须**返回真实 `Module::descriptor()`（或与之等价的 `catalog_descriptor()` 同源实现）。禁止手写第二份 `provides`/`requires`。

Profile 启用某 Module 但二进制未编入对应 Cargo feature → **启动失败**（`require_feature`），禁止静默少挂模块。Feature 只裁体积，不表达第二套启停协议；启停权威是 `profile.toml` + Bundle。

依赖与 Seam **只**声明在 `ModuleDescriptor`（`depends_on` / `provides` / `requires`）。根 `modules.toml` 只登记 id / crate / feature / contract / descriptor；**禁止**再写运行时 `requires` 数组（与 descriptor 双源）。Compose `resolve_with_catalog` / `preflight_seams` 只读 descriptor。

### 2.4 Bundle / Profile / 薄宿主

1. Bundle = `bundles/*.bundle.toml`（patch-by-id）。
2. Profile = `apps/<name>/profile.toml` + 薄宿主：`resolve_profile` → assemble Modules → Contribution。
3. Admin host 组装主干：
   构造 typed `HostServices` → `ModuleAppBuilder` → `register()` →
   `ModuleRegistration` → 应用迁移 → `start` → 挂载 Axum `State`/`FromRef` →
   `finish()`。模块工厂经 `module_builds` 从 `HostServices` 取具体槽位，禁止
   TypeId 服务定位器。
4. Host `wiring/` 按关注点拆分；`host::build` **只编排**，禁止重新长成 God Assembler。
   预算与 OpenAPI 分片规则见 [ADR-024](ADR/024-host-thinness-budget.md)：Admin CRUD OpenAPI
   仅从 `AdminResourceContribution` 收获。
5. **禁止** `forge_kernel::di` / `Container` / `Inject` / 请求路径服务查找。
   Seeders 自带依赖；HTTP 用 Axum extractors。页面缓存以 TanStack Query 为准。
   详见 ADR-025。
6. **产品 SKU（ADR-034）**：SKU **就是** Profile，不新增第六名词。每个 SKU 的 Cargo
   feature 集写在该 profile 的 `[compile].features`（编制期与运行期单一权威；
   `scripts/build-profile.mjs --check` 校验 bundles 启用模块的 feature 覆盖）。
   - **裁剪边界**：只裁平台控制面（产品/租户/菜单管理路由、菜单种子、前端页面）；
     **不裁**租户/产品数据模型、绑定、RBAC、会话、菜单解析、RLS 与运维面。
   - 平台控制面须在 `forge-module-system` 的 `platform-console` feature 下编写/门控
     （host feature `module-console` 转发）；控制面路由前缀经 `console_route_prefixes()`，
     权限码、菜单种子与 `AdminResourceSpec`（`system.tenants`、`system.menus`）同门控；
     禁止往无门控的恒链接部分加管理端路由或菜单。
   - 「编译期缺席」指**注册面**（路由 catalog、前缀、菜单种子、权限码、AdminResource、
     前端清单）缺席 → API 404；handler 源文件可留在 system 内并由 dead_code 容忍
     （ADR-023：不抽独立 console crate）。
   - 新增功能须能回答归属：Kernel / Console / Product module；新增 SKU 须登记
     `[compile]` 并纳入 strip matrix。
   - 前端新页面须经 `generate-admin-spec.mjs` → `runtime/bundled-pages.ts` 接入；禁止恢复
     `import.meta.glob` 全量页面发现。active keys 由导出 schema 的资源/槽与
     `compiled_modules` / `compiled_features` SKU 信号推导（ADR-034）。
   - 新增 SKU 是架构评审（修订 ADR-034），不是每次交付的配置项。

### 2.5 Contribution 槽（现行）

Modules return the fixed `forge_assembly::ModuleContributions` aggregate.
Merge/validate happens over named fields; `TypeId -> Box<dyn Any>` contribution
registries and downcast access are forbidden.

| 槽 | 用途 |
|----|------|
| `MenuContribution` / `PermissionContribution` | 菜单种子 / 权限码 |
| `RouterContribution` / `PublicRouterContribution` / `MemberRouterContribution` | 受保护 / 公开 / 会员已认证路由（ADR-029） |
| `AdminResourceContribution` | 资源规格（审计与 CRUD） |
| `ResourceProviderContribution` | CRUD provider（按 resource id） |
| `MigrationContribution` | 模块 SQL 片段 + owner |
| `JobHandlerContribution`（`forge-jobs`） | Job 定义 + handler；host 只安装进 `JobRegistry` |
| `RunKindContribution`（`forge-run`） | 模块声明的 durable run kind；host 仅在 Module 启用且贡献存在时挂 executor |
| `CapabilityContribution`（Plan 1+） | 原子 `CapabilityBinding`（descriptor + invoker）；见 [ADR-022](ADR/022-contribution-contract-metadata.md) |

样板 CRUD：[`forge-module-crm`](../crates/modules/app/forge-module-crm)。
产品模块（commerce bundle）：[`forge-module-distribution`](../crates/modules/hosted/forge-module-distribution)、[`forge-module-mall`](../crates/modules/app/forge-module-mall)、[`forge-module-cms`](../crates/modules/app/forge-module-cms)。启用需 host feature + Bundle/Profile；UI 仅在导出 schema 含对应 `component_key` 或 SKU 编译信号（`compiled_modules` / `compiled_features`）激活时经 `runtime/bundled-pages.ts` 静态清单进入打包（`check-strip-matrix`：base / mall / full / commerce-sku）。

### 2.6 权限 / 菜单

- 权限码：`{resource}.{action}`；审计读 `audit.read`。**数据范围不再是权限码**（`{resource}.scope.*` 已删除），由角色属性 `data_scope` 表达（[ADR-028](ADR/028-rbac-role-model.md)）。
- 授权事实源：菜单/按钮节点。每个已发布权限码必须至少有一个 `menu`/`link`/`button` 节点承载（`tests/menu_coverage.rs` + `tests/rbac_menu_coverage.rs` 兜底）；`dir` 节点不得携带 `permission`。
- 按钮节点：`button_seed(parent, code, zh, en, sort, owner, surface)`；`menu_type="button"`，父级为 `dir|menu`，必带权限码，不得带路由/显示字段；`surface` 为显式值（`control` / `base` / `capability`）。
- 菜单：`component_key` 与 `apps/forge-admin/web/src/modules/**/meta.ts` 的 `key` 同名（由生成的 `runtime/bundled-pages.ts` 经 `src/runtime/registry.ts` 激活）；`title_i18n` 用 `i18n_map(zh, en)`。

### 2.7 领域结构（复杂 Module 内部）

判据、全项目盘点与迁移顺序：[`DOMAIN-STRUCTURE.md`](DOMAIN-STRUCTURE.md)。以下为不变量，违反即不合规：

- **变更边界即模块边界**：一个子域拥有自己的不变量、端口、适配器、路由、权限与迁移片段，同处一处。
- **领域规则无 I/O**：状态机、库存、金额、额度写在纯领域层并由单测固定；存储适配器只做持久化。
- **端口即角色**：trait 服务单一消费者角色；方法集几乎不相交的调用方必须拆端口，禁止万能 store 门面。
- **一个事实一个来源**：同一规则不得在多个适配器各写一遍；同端口多后端必须共享参数化 contract test，否则不得保留第二个实现。
- **传输层不承载规则**：handler 只做协议映射与授权，跨上下文编排只在 application service。
- **先固定行为再重构**：结构改动前先有 characterization 用例，重构中行为不变；URL、权限码、resource id 不为拆文件而变。
- 行数不是拆分依据；生成代码、映射表、迁移文本可以长。

---

## 3. Resource / 鉴权（AdminRuntime）

四维（ADR-002/013）一律显式声明，默认拒绝未声明动作：

| 维 | 约定 |
|----|------|
| Resource | `AdminResourceSpec::new(id, "{id}.access")` |
| Action | `.action("create"|"update"|"delete", …)` |
| Record / Field | `.fields([...])`；写路径拒绝 mass assignment |
| Scope | Entry + dept/attr scope；行级范围由身份 attrs `data_scope`/`dept_id`/`dept_scope`/`data_scope_depts` 决定（`.scope_by_dept` 只声明默认部门列） |

软删 / 乐观锁 / Excel：

- `.soft_delete("deleted")` → recycle/restore/purge
- `.optimistic_lock("version")` → `If-Match`
- `mount_resource_crud` 自带 `export.xlsx` / `import`

字段校验（`FieldValidation`，声明即强制）：create 补默认后校验；PATCH 只校验提交字段；PUT 按替换后可写记录校验；失败 HTTP 400 / `validation_failed`。

会话：缓存可有，**权威**以 `perm_version` / 用户状态为准。

---

## 4. 前端约定

1. **单一产品前端**：仅 `apps/forge-admin/web`（Ant Design Pro）。分层：`app → layout → ui → runtime → core → spec`；页面在 `src/modules/<域>/<页>/{meta.ts,page.tsx}`。依赖方向由 `dependency-cruiser`（`pnpm --filter forge-admin-web run check:layers`）以 **error** 强制。
2. 资源定义在 `web/src/core` / `web/src/spec`；页面不维护平行 `resources.ts`。
3. `component_key` 必须在对应 `meta.ts` 声明，并由 `generate-admin-spec.mjs` 产出的 `runtime/bundled-pages.ts` + SKU 驱动的 schema active keys 激活（资源/槽来自 schema，模块/控制面拥有的 shell 页面按导出 schema 的 `compiled_modules` / `compiled_features` 门控；禁止 `import.meta.glob` 全量发现）。未启用模块的 UI 不得进入依赖图。跨模块 UI 用 `UiSlotContribution` + `<SlotRenderer slot="…" />`（见 `docs/MODULE-AUTHORING.md`）。`forge-module-*` 只可依赖平台 crate 与其他模块的 `*-api`（负例：`check-dep-edges.ps1 -Fixture bad-module-dep`）。
4. 文案：运行时入口 `web/src/core/platform/i18n`；词典按域拆分于 `web/src/core/i18n/locales/{en,zh}/*.ts` 后合并，EN/ZH 键对齐。
5. API：`credentials: "include"`；401 由 `@/core` HTTP 客户端统一回登录。
6. 导出 `src/runtime/manifest.ts`（`schemaChecksum` + `componentKeys`）。
7. 修改后跑：`pnpm --filter forge-admin-web lint typecheck test build`、`pnpm --filter forge-admin-web run check:layers`、`node scripts/check-admin-frontends.mjs`、`scripts/check-frontend-isolation.sh`；模块裁剪面跑 `scripts/check-strip-matrix.ps1`（base / mall / full / commerce-sku）。
8. **交互表面（同场景同形；页面显式选择）**：

   - 表面由页面显式选择组件变体；禁止运行时按字段数或数据类型自动推断。
   - 确认 / 危险操作：工具栏或批量动作用 `App.useApp().modal.confirm`，行内动作用 `Popconfirm`；确认按钮必须 `danger`，`okText` 用动作词（删除 / 停用 / 撤销 / 作废），不得只写“确定”。
   - 确认框只放说明；需要用户输入时改用表单表面（`Modal` + `Form`），不得在 `modal.confirm` 里塞 `Input`，也不得用表单弹窗替代确认。
   - 表单表面：默认 `CrudModalPage`；长表单或含 `menuTree` / `permissionCodes` 等树选择器用 `CrudDrawerPage`；需要第三种形式时单独写页面，不为个例改共享组件。
   - 只读详情用详情表面；表格型子任务（回收站、字典类型管理）用 Drawer；**表格不放进 Modal**；多步骤或需编辑子表用独立路由页。
   - 尺寸、断点与移动端行为由代码单一来源负责：`src/core/platform/dialogs.ts` 的 `DIALOG_WIDTHS` 与 `src/styles/dialogs.css`；本文件不复制像素值。
   - 使用 `useForm` 的表单弹窗用 `forceRender`；只有无表单实例的状态型弹窗才用 `destroyOnHidden`。

9. **控件由数据语义决定**（规则适用于所有页面）：

   | 数据语义 | 控件 | 示例 |
   |----------|------|------|
   | 布尔开关（enabled / visible / create_refund） | `Switch` | 菜单可见、凭据启用、免运费 |
   | 枚举状态（`status` / `kind` / `stage`，即使只有两个值） | `Select` + i18n 选项；表格用彩色 `Tag`；筛选用 `Select` | 用户状态、商品状态、CMS 发布状态 |
   | 少量互斥枚举且表单内直接可见（≤3 项） | `Radio.Group` | 是/否语义的选择 |
   | 可多选枚举 | `Select mode="multiple"` / `TagsField` | 渠道、角色、标签 |
   | 实体引用（`*_id` 指向其他资源） | `asyncSelect` 关系选择器（服务端搜索）；禁止裸文本框 | 负责人、部门、客户、订单、商品、租户 |
   | 自由文本 | `Input` / `Input.TextArea` | 名称、备注、正文 |
   | 数值 | `InputNumber`（带 `min`/`max`/`precision`） | 金额、库存、比例 |
   | 时间 | `DatePicker` / `DatePicker.RangePicker` | 有效期、发布时间 |
   | 敏感串 | `Input.Password` | 密钥、AppSecret |
   | JSON | `Input.TextArea` + 提交前校验 | 规格参数、变量 |

   - 不把枚举或布尔做成自由文本；不把布尔做成下拉；开关只表达布尔，不表达 status。
   - 二进制状态（active/disabled 字符串）仍用 `Select` 并以 `Tag` 展示，不用 `Switch`。
   - 状态值必须翻译；表格不得直接显示 `on_sale`、`disabled` 等原始值。
   - 筛选与表单一致：实体筛选用选择器（按名称搜索，`asyncSelect`），枚举筛选用下拉，关键词搜索统一走 `q`。
   - 关系选择器服务端搜索：输入时带 `q`，已选值按 `filters[id][in]` 回显；共享预设见 `src/core/crud/presets.ts`，标签解析见 `useAsyncLabels` / `useMemberLabels`。

10. **页面形态**（同场景必须同形；形态显式登记）：

    | 场景 | 形态 | 约束 |
    |------|------|------|
    | A. 标准 CRUD 列表 | `CrudModalPage`（默认）/ `CrudDrawerPage`（长表单/树选择） | 禁止手写第二套 CRUD 壳；资源定义在 `core/spec` |
    | B. 服务端分页/只读列表（审计、会话、日志、任务、文件、消息） | `AdminPage` + `fa-filter-card`（筛选行）+ `fa-card fa-table-card`（搜索+表格） | 服务端分页；`AdminState` / `ListSurfacePending` 空态与骨架；页面操作放 `AdminPage extra` |
    | C. 设置/工作台聚合（支付、渠道、存储、商城、分销、内容） | `AdminPage` + `Tabs`，每个 Tab 一个 `fa-card`，各自独立保存 | 卡片统一 `fa-card`；不同 Tab 的表格/表单互不嵌套 |
    | D. AI 工作台（仅 `infra/ai/*`） | `AiPageToolbar` / `AiDataSurface` / `AiSection` 域内私有表面，域内必须一致 | 不得在 AI 域外复用，也不得在单个 AI 页面另起页壳 |
    | E. 聊天 / 仪表盘 | 专用布局 | 仅 `ops.assistant`、`dashboard`；其余页面不得自建页壳 |

    - 所有内容卡片使用 `fa-card`（表格卡可加 `fa-table-card`）；不得混用原生无类名 `Card`。
    - 布局层级：页面操作在 `AdminPage extra`，筛选/搜索在表格卡片顶部，不把标题、操作、搜索塞进同一行。
    - 新增页面必须在 `src/runtime/page-archetypes.ts` 显式登记形态（`table` / `settings` / `dashboard` / `chat` / `form`）；该文件是形态清单的单一来源。

---

## 5. 数据与迁移

规范细读：[`MIGRATIONS.md`](MIGRATIONS.md)；决策：[ADR-033](ADR/033-versioned-migrations.md)。

- **永不编辑已应用迁移**：checksum（name+SQL）不可变；发现错误就追加新版本修复。
- **每个 owner 一个版本命名空间**：v1 基线为 `<owner>/src/migrations/0001_baseline.sql`；
  后续 `NNNN_snake_name.sql` 追加注册，不重排、不复用版本号。
- **`migrations/` 目录只放 SQL**：宿主编排代码在
  `apps/forge-admin/server/src/database/schema.rs` /
  `apps/forge-admin/server/src/database/runner.rs`；引擎在
  `forge-data` / `forge-data-postgres`。禁止把 Rust 模块文件放进 SQL 目录。
- v1 基线由 `scripts/migrations.lock.json` 冻结；发布后只能追加版本
  （`--update-lock` 仅在首次发布前使用）。
- **expand-contract**：同一版本只允许 additive DDL；删除/改名/改类型/
  加 NOT NULL 等破坏性变更放到下一版本；大表回填走幂等 Job，不放进启动迁移；
  `CREATE INDEX CONCURRENTLY` 使用非事务片段并单独成片。
- 执行：全局 advisory lock 覆盖 host+Modules；宿主先于 Modules；
  事务片段 SQL 与账本同事务；失败即停止。无 down 迁移，回滚=上一版应用。
- `FORGE_MIGRATION_MODE=boot|verify|off`：生产 Pod 用 `verify`，
  发布 Job 用 `boot` 执行 `forge-admin migrate up`（同一锁定运行内应用
  `forge.host.rls` 事后迁移）。
- RLS 策略由版本化的事后 owner `forge.host.rls` 安装（不在启动时动态生成）；
  新建租户表的迁移必须同时声明策略，或追加新的 rls 版本；启动只做校验。
- 迁移片段注册表由 `modules.toml` 生成（禁止手写清单）；启动会断言“生成注册表 = 实际汇编的 Module contributions”，
  不一致即 fail closed（CLI 与启动永远迁移同一集合）。
- 线性账本由 Profile 进程拥有；Module 经 `MigrationContribution` 登记片段。
- 组装顺序：Contribution 取出 fragments → `database::apply` → 再
  `ModuleRegistration::start`；请求 DI 密封可在 start 之后。
- Seed 是代码（密码哈希/幂等修复/租户 provision），位于 app 的 `src/seed/`；
  不把程序化种子伪装成静态 SQL。
- 菜单归属仅为 `owner_id`（`forge.module.*`）；无 `plugin_id` / extension 双写。
- Postgres 是产品事实来源；Redis 仅会话/验证码/锁定（可选）。

---

## 6. HTTP / 可观测 / 安全

- 宿主 OpenAPI / `wiring` 瘦身预算见 [ADR-024](ADR/024-host-thinness-budget.md)。
- 错误对外脱敏；细节只进 tracing。
- 登录限流；body 上限；Security headers；同源 SPA：HttpOnly `forge_session` + SameSite=Lax。
- 管理写操作必须进审计（`AuditSink`）。
- `/health` `/ready` `/metrics`（metrics 需 token）。
- `/ready` 必须反映关键依赖：`checks.db` / `object_store` / `job_queue`；失败返回 503。
- 领域失败计数 `forge_domain_failures_total{kind}`：`login` / `delivery` / `job` / `webhook`。
- `--role worker` 无 HTTP：刷新 `FORGE_WORKER_PROBE_PATH`（默认 `.dev/worker.probe`）。
- 运维手册：[ops/RUNBOOKS.md](ops/RUNBOOKS.md)、告警面板：[ops/DASHBOARDS.md](ops/DASHBOARDS.md)。
- 具名路由 `resource.action`；反查 URL 走 `UrlGenerator`。

---

## 7. AI 协作工作流

形状选择（CRUD / Command / Job / Event / Tool projection）见 [`AUTHORING.md`](AUTHORING.md)；
禁止以业务模板生成器代替 Contribution + 测试。

实现新业务资源时，一次性交付：

1. `crates/modules/<kind>/forge-module-<name>/`（`Module` + Contribution + Resource；包名与叶子目录一致；`<kind>` = `module_kind`）
2. 根 `Cargo.toml` members + workspace.dependency + `bundles/*.bundle.toml` 行
3. Profile host：静态依赖 + feature（可选裁剪）；`catalog::describe` / `require_feature` 覆盖新 id
4. 产品前端：资源/i18n + `modules/**/meta.ts` + 页面
5. 表结构：优先 `MigrationContribution` 片段；历史冻结版本不得改写
6. 跑：`cargo check -p forge-admin-server`、`scripts/check-standards.ps1`、`scripts/check-dep-edges.ps1`、`node scripts/check-admin-frontends.mjs`

**不要**：复活 Extension/plugins/capabilities；在 `examples/` 自研 SPA；第二 HTTP 框架 / 迷你 ORM；codegen / `--wire` / Filament Form DSL 主路径；Temporal History 内嵌 / 迷你 Langfuse 作为产品功能。

---

## 8. 稳定性与文档

- 公开面分级见 [`STABILITY.md`](STABILITY.md)。改 stable-intent API 必须写 CHANGELOG。
- 格式升级见 [`UPGRADING.md`](UPGRADING.md)。
- 启动、配置、AI、测试、排障与用户操作分别以 [`GETTING-STARTED.md`](GETTING-STARTED.md)、[`CONFIGURATION.md`](CONFIGURATION.md)、[`AI-PLATFORM.md`](AI-PLATFORM.md)、[`TESTING.md`](TESTING.md)、[`TROUBLESHOOTING.md`](TROUBLESHOOTING.md)、[`USER-GUIDE.md`](USER-GUIDE.md) 为可发现入口。
- 文档分层：L0 入口（README / AGENTS / docs/README）只放指针与硬规则；L1 规范（本文件 / Accepted ADR / PLATFORM-CONTRACTS / DOMAIN-STRUCTURE / MIGRATIONS）只写不变量与判据；L2 操作（how-to / ops / security）写可执行步骤；L3 历史只在 [`archive/`](archive/README.md)。
- 每篇 live 文档必须带 frontmatter：`audience`（developer / operator / maintainer / security / product / design）、`status: active`、`title`。ADR 用 `Status:` + `Date:` 行，并登记在 [`ADR/README.md`](ADR/README.md)。
- 单一事实源：模块清单/kind 只来自 `modules.toml`；命令只来自 GETTING-STARTED / scripts；阈值只在 `ops/DASHBOARDS.md`；路由与权限指向 OpenAPI/route catalog。文档不复制易变清单。
- 计划与设计过程不进入 `docs/` 正文：进行中的计划放 `docs/superpowers/`，完成后移入 `docs/archive/superpowers/`；live 文档与 CI 不得引用历史目录。
- 文档门禁：`node scripts/check-docs-links.mjs`（自动发现 live docs、模板路径、命令目标）、`node scripts/check-docs-claims.mjs`、`node scripts/check-docs-meta.mjs`。
- 统一模型网关运维见 [`ops/AI-MODEL-GATEWAY.md`](ops/AI-MODEL-GATEWAY.md) 与 [`ADR-026`](ADR/026-ai-model-gateway.md)：业务只通过 `AiGateway` + RouteKey；禁止硬编码上游模型名；无 Purpose / 旧 policy JSON 兼容路径。
- 交互式 Assistant 走 `forge-agent::AgentDriver`（turn/run/event），不得另起 chat 引擎或复活 `/admin/assistant/chat`；流式与非流式共用 `AiGateway` 准入/预算/账本。边界门禁：`node scripts/check-agent-runtime-boundaries.mjs`。细则见 [`AI-PLATFORM.md`](AI-PLATFORM.md)。
- AI/人类协作的会话协议、证据格式和文档更新矩阵见 [`AI-COLLABORATION.md`](AI-COLLABORATION.md)；规范冲突仍以本文件为最高优先级。
- `docs/superpowers/`、`docs/archive/` 不作现行规范；与本文件冲突时以本文件为准。
