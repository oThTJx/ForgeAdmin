> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Admin 前端架构重构设计

- 状态：待评审（v2，已过一轮可实施性复查）
- 日期：2026-12-10
- 范围：`apps/forge-admin/web`（仅前端，不含 Rust 侧）
- 输入：现有代码实测 + MineAdmin-Vue / madong-single / vue-fastapi-admin 三仓目录对照 + builder-check 复查

---

## 1. 背景与意图

### 1.1 触发点

维护者反馈"目录结构看着不行"，对比三个 Vue 后台模板后差异明显。实测后确认：**差异本身不是问题，问题是四处可验证的结构缺陷 + 一处现存功能缺陷**。

### 1.2 现状实测（基线）

| 指标 | 数值 |
|---|---|
| 源文件 | 229（`ts`/`tsx`） |
| 代码行 | 34,637 |
| `tsc --noEmit` | 通过 |
| `node scripts/check-admin-frontends.mjs` | 通过 |
| 测试文件 | 87 |
| `component_key`（registry 实际键数） | 40 |
| `import from "@/admin"` 的文件 | 51 |
| `admin/modules/**` 反向 import `@/admin` | 15（与 barrel 构成环） |
| `pages/` 小于 400 字节的转发壳 | 14 / 38 |
| `crud-page.tsx` | 1820 行（`CrudPage` 单函数占 685–1878） |

### 1.3 结构缺陷

**D1 — 同一页面出现在三处。** 支付配置页位于 `pages/payment.tsx`（93 字节壳）、`admin/modules/payment/PaymentConfigPage.tsx`（943 行真身）、`registry.tsx`（注册项）。删掉 14 个壳不会把复杂度转移给任何调用方。

**D2 — barrel 环。** `admin/index.ts`（271 行、近 150 导出）导出 `./modules/storage`；15 个 `admin/modules/**` 反向 `from "@/admin"`。

**D3 — 依赖方向倒置。** 领域层 import UI（`@/components` 20 处）、运行时（`@/shell` 9 处）、app 根（`@/forge-client` 8 处）；`components/SliderCaptcha.tsx` 又反向 import `@/forge-client`。**没有任何门禁检查层间方向。**

**D4 — 三张重复真值表。** 同一个 `component_key` 集合被维护了三遍：`registry.tsx`（生成）、`PAGE_ARCHETYPES`（40 条手写，`shell/page-archetypes.ts`）、`IMPORT_CATALOG`（142 行手写，`scripts/generate-admin-spec.mjs:184-326`）。新增一个页面要同时改三处，否则 `tests/shell/page-archetypes.test.ts` 或生成器断言会红。

### 1.4 功能缺陷（顺带修复）

**D5 — 401 会话失效通道未接线。** `admin/http/client.ts:57` 定义了 `setUnauthorizedHandler` 并在 `:192` 导出，但**全仓没有任何调用点**。`client.get/post` 收到 401 直接 throw（`client.ts:131-138`），不走 Refine 的 `onError`。也就是说：会话失效后「清缓存 + 跳登录」目前只依赖 `<Authenticated>` 的重新 `check()`，而没有兜住"任何后台请求突然 401"的路径。

### 1.5 为什么现在做

缺陷都在放大：`modules/ai/` 已 19 文件平铺，`crud-page.tsx` 已 1820 行，新增页面要动三张表。继续加页面，成本按平方增长。

---

## 2. 目标 / 非目标 / 反目标

### 2.1 目标

1. **一个页面只在一个地方**——看到 `system.users` 直接走到目录，不需要第二跳。
2. **依赖方向由工具强制**，不靠 review 记忆。
3. **新增一个页面 = 新增一个目录**，不改任何共享文件、不跑 codegen 去修另一张表。
4. **数据路径唯一**：服务端状态只有 TanStack Query 一条。
5. 迁移过程中 `tsc`、测试、现有门禁始终为绿。

### 2.2 非目标

- 不改任何页面的视觉、交互、文案。
- 不改后端契约：`admin-schema.json` 结构、`component_key` 取值、OpenAPI 均不动。
- 不追求"目录长得像 MineAdmin"。它们的 `views/*` 前提是"文件路径即路由"，本项目是"`component_key` 即路由"，形态必然不同。

### 2.3 反目标（即使技术可行也算失败）

- 重构后新人仍需在两个目录间跳转才能找到一个页面。
- 引入一层没有实现、只做转发的目录（本次要消除的正是这种）。
- 为了"看起来统一"把有差异的页面压进同一个抽象。
- 用正则扫描 import 代替真正的依赖图工具。
- 用"glob 全量"换掉"schema 激活"后，schema 里没有的资源反而在菜单里出现并 404。

---

## 3. 约束

| 类型 | 约束 |
|---|---|
| 运行时 | React 19 + Vite 6 + TypeScript 5.7（`isolatedModules: true`） |
| UI | Ant Design 5 + `@ant-design/pro-components`（已在用，含 ProTable） |
| 数据 | TanStack Query 5 是唯一服务端缓存（AGENTS.md 既有规定） |
| 路由 | react-router 7 + 后端菜单树下发 + `component_key` 查表 |
| i18n | i18next / react-i18next，`resources` 形状为 `{ translation: {...} }` |
| 打包 | 单包，不引入 `packages/` workspace，不引入微前端 |
| 契约 | `spec/admin-schema.json` 与其 SHA-256 校验和机制保留 |
| 现状语义 | `component_key` 的存在性由 schema 决定（feature-gated 页面文件常驻、注册项按 schema 出现），**本次不改变该语义** |

---

## 4. 方案选择

五处岔路口，已确认选择，记录权衡备查。

### Q1 顶层分层 → **A：五层**

`app/` `spec/` `core/` `modules/` `ui/` `runtime/`（+ `layout/`）。

- 放弃 B（只搬根文件）：`admin/` 名实不符和 barrel 环仍在，等于没治病。
- 放弃 C（Feature-Sliced Design）：`entities/features` 在本项目无对应物，会造空层。

### Q2 页面落点 → **A：三层、一页一目录**

`modules/<域>/<页>/{meta.ts,page.tsx}`，域取 `component_key` 前一两段，域内最多再一层分组。

- 放弃 B（完全镜像点分 key）：最深 5 层，且把后端命名 `system.infra` 泄漏到文件系统；一个只渲染 3 行的 CRUD 页要配 5 层目录。
- 放弃 C（维持扁平）：现状，`modules/ai/` 已 19 文件平铺。

### Q3 Refine → **B：移除**

- 放弃 A（收窄保留）：两条数据路径继续并存。
- 放弃 C（加深）：违反 TanStack Query 唯一缓存的既有规定，且对 dashboard / server-monitor / assistant 流式页无收益。
- 成本实测：源码 10 处引用（`useGetIdentity` 1、`useLogout` 3、`useLogin` 1、App 装配 5），测试 6 处引用。

### Q4 CRUD 引擎 → **B：组合式**

改为 `useCrudList()` + 若干聚焦组件，页面自己组装。保留 ProTable 作为表格渲染器（现状已在用，不替换）。

- 放弃 A（原地拆文件）：接口仍是巨型 props，差异仍被压在共享文件里。
- 放弃 C（改为直接用 ProTable）：ProTable 表达不了 `AdminResourceSpec` 的列/编辑器/权限前缀/导入导出/回收站；现状其实已是"ProTable 外面包一层"，问题在这层有 1190 行。

### Q5 边界强制 → **B：dependency-cruiser**（+ ESLint 轻量规则做编辑器提醒）

- 放弃 A（扩自写脚本）：正则扫 import 不可靠（别名、动态 import、`import type`），且表达不了"层"。
- 放弃 C（只用 ESLint）：表达力弱于 dep-cruiser，检不出"环"。

---

## 5. 目标结构

### 5.1 顶层

```
apps/forge-admin/web/src/
  app/            装配：入口、路由、provider
  spec/           契约与生成物：admin-schema.json、generated.ts、active-keys.ts、api-types.ts
  core/           平台能力：http / auth / access / menu / resources / query / i18n / crud / platform
  runtime/        壳运行时：tabs / query-client / lazy-page / prefetch / polling / page-archetypes / registry
  ui/             通用组件：AdminPage / AdminState / error-boundary / icons / skeletons / compact
  layout/         应用外壳：AdminLayout / MultiTabs / Header / SettingsDrawer
  modules/        业务页面（见 5.2）
  styles/         不变
```

`pages/`、`admin/`、`shell/`、`components/` 四个目录全部消失。

### 5.2 页面落点

规则：

1. 每个页面一个目录，固定 `meta.ts` + `page.tsx`。
2. 页面私有的 `api.ts`、`types.ts`、`model.ts`、`parts/` 与页面同目录。
3. 域内被多页共享的 `api.ts` / `types.ts` 上提到域目录（如 `infra/ai/api.ts`）。
4. 非菜单页（登录）放 `app/routes/login/`，不参与 registry。

**`key → 目录` 是满射，不是双射。** `${path}` 以一个 `component_key` 对应一个目录；`system.dicts` 一个目录对应两个 schema 资源（`dict_types` + `dict_items`，现状 `pages/dicts.tsx` 已是如此），由 `page.tsx` 内部处理，`meta.ts` 不需要知道。

44 个页面目录：当前 registry 的 40 个键，加 4 个尚未进 registry 的 feature-gated 页面（`biz.mall`、`biz.distribution`、`biz.affiliate`、`ops.mcp`）。

| key | 路径 |
|---|---|
| `dashboard` | `modules/dashboard/` |
| `profile` | `modules/profile/` |
| `system.users` | `modules/system/users/` |
| `system.roles` | `modules/system/roles/` |
| `system.menus` | `modules/system/menus/` |
| `system.depts` | `modules/system/depts/` |
| `system.dicts` | `modules/system/dicts/` |
| `system.params` | `modules/system/params/` |
| `monitor.sessions` | `modules/monitor/sessions/` |
| `monitor.login_logs` | `modules/monitor/login-logs/` |
| `monitor.audit` | `modules/monitor/audit/` |
| `monitor.server` | `modules/monitor/server/` |
| `ops.jobs` | `modules/ops/jobs/` |
| `ops.files` | `modules/ops/files/` |
| `ops.runs` | `modules/ops/runs/` |
| `ops.assistant` | `modules/ops/assistant/` |
| `ops.kb` | `modules/ops/kb/` |
| `ops.mcp` | `modules/ops/mcp/` |
| `ops.messaging.inbox` | `modules/ops/messaging/inbox/` |
| `ops.messaging.campaigns` | `modules/ops/messaging/campaigns/` |
| `ops.messaging.deliveries` | `modules/ops/messaging/deliveries/` |
| `system.infra.ai.overview` | `modules/infra/ai/overview/` |
| `system.infra.ai.connections` | `modules/infra/ai/connections/` |
| `system.infra.ai.models` | `modules/infra/ai/models/` |
| `system.infra.ai.routes` | `modules/infra/ai/routes/` |
| `system.infra.ai.prompts` | `modules/infra/ai/prompts/` |
| `system.infra.ai.invocations` | `modules/infra/ai/invocations/` |
| `system.infra.ai.usage` | `modules/infra/ai/usage/` |
| `system.infra.channels` | `modules/infra/channels/` |
| `system.infra.mail` | `modules/infra/mail/` |
| `system.infra.sms` | `modules/infra/sms/` |
| `system.infra.storage` | `modules/infra/storage/` |
| `system.infra.payment` | `modules/infra/payment/` |
| `system.infra.payment.operations` | `modules/infra/payment/operations/` |
| `biz.orders` | `modules/biz/orders/` |
| `biz.crm.customers` | `modules/biz/crm/customers/` |
| `biz.crm.contacts` | `modules/biz/crm/contacts/` |
| `biz.crm.opportunities` | `modules/biz/crm/opportunities/` |
| `biz.crm.activities` | `modules/biz/crm/activities/` |
| `biz.crm.products` | `modules/biz/crm/products/` |
| `member.users` | `modules/member/users/` |
| `biz.mall` | `modules/biz/mall/` |
| `biz.distribution` | `modules/biz/distribution/` |
| `biz.affiliate` | `modules/biz/affiliate/` |

`biz.mall` / `biz.distribution` / `biz.affiliate` / `ops.mcp` 为 feature-gated：目录与 `meta.ts` 常驻，**是否进入 `componentRegistry` 仍由 schema 决定**（见 5.3）。迁移后 `PAGE_ALLOWLIST` 与 `FEATURE_GATED_KEYS` 两张例外表一并删除。

### 5.3 registry：三张真值表收敛为两张

**问题**：现状 `registry.tsx` 由 `generate-admin-spec.mjs` 无条件重写（`:181` 算路径、`:442-469` 输出）。如果只把 registry 换成 glob 聚合器而不改生成器，任何人跑一次 `pnpm generate:admin-spec` 就会把它覆盖回去。

**根因**：生成器把两件事混在一次输出里——(a) 当前 schema **激活了哪些键**；(b) 每个键**指向哪个组件**。(a) 是 schema 的职责，(b) 是文件系统的职责。

**方案**：把两者拆开。

| 真相源 | 产物 | 谁维护 |
|---|---|---|
| schema | `spec/generated.ts`（资源元数据）+ `spec/active-keys.ts`（激活键清单） | `generate-admin-spec.mjs` 生成 |
| 文件系统 | `modules/**/meta.ts`（键 + 骨架 + 加载器） | 每页作者手写，零共享表 |

生成器删除 `IMPORT_CATALOG`（`:184-326`）与 `registry.tsx` 输出；保留 `RESOURCE_COMPONENT_MAP` / `SHELL_KEYS` 用于从 schema 计算激活键。

```ts
// modules/system/users/meta.ts
import type { PageMeta } from "@/core/page-meta";

const meta: PageMeta = {
  key: "system.users",
  archetype: "table",
  load: () => import("./page"),
};
export default meta;
```

```ts
// runtime/registry.ts
import type { ComponentType } from "react";
import { ACTIVE_COMPONENT_KEYS } from "@/spec/active-keys";
import type { PageMeta } from "@/core/page-meta";
import { createLazyPage } from "@/runtime/lazy-page";

const discovered = import.meta.glob("../modules/**/meta.ts", { eager: true }) as
  Record<string, { default: PageMeta }>;

const declared = new Map(
  Object.values(discovered).map((m) => [m.default.key, m.default]),
);
const active = new Set<string>(ACTIVE_COMPONENT_KEYS);

/** 只有 schema 激活的键才进入运行时表——feature-gate 语义不变。 */
export const pages = new Map(
  [...declared].filter(([key]) => active.has(key)),
);

const lazy = new Map(
  [...pages].map(([key, meta]) => [
    key,
    createLazyPage(() => meta.load().then((m) => m.default)),
  ]),
);

export const componentRegistry: Record<string, ComponentType> =
  Object.fromEntries([...lazy].map(([key, page]) => [key, page.Component]));

export const componentPreloaders: Record<string, () => Promise<void>> =
  Object.fromEntries([...lazy].map(([key, page]) => [key, page.preload]));
```

**为什么 registry 落在 `runtime/` 而不是 `app/`**：`layout/TabKeepAlive.tsx:16` 直接消费 registry，若它落在 `app/`，`layout → app` 就是反向依赖。放在 `runtime/` 后，`layout → runtime` 合法，`menu-context`（`app/`）→ `runtime` 也合法。代价是 `runtime` 需要一条**唯一且窄的例外**：允许 `runtime/registry.ts` import `modules/**/meta.ts`，除此之外 `runtime` 不得见 `modules`。同时约束 `modules/**/meta.ts` 只能 import `core/page-meta`，否则 `runtime → modules → runtime` 成环。

关键点：

- `createLazyPage` 的 loader 签名是 `() => Promise<ComponentType>`（`runtime/lazy-page.ts:31`），**不是** module，所以必须 `.then((m) => m.default)`。包装只在 registry 一处发生，`preload`/`retry` 闭包语义保持（`TabErrorBoundary` 的 `retryComponent` 继续可用）。
- `componentRegistry` / `componentPreloaders` 的**形状与现在完全一致**，`TabKeepAlive.tsx:39`、`prefetch.ts:1`、`manifest.ts:2`、`menu-context.tsx:51` 四个消费方零改动。
- feature-gate：schema 未激活的键不进 `pages` → `componentRegistry[k]` 为 `undefined` → `menu-context` 的 `isKnown` 继续正确过滤菜单。**不会出现"菜单里有、点开 404"**。
- 新增页面 = 新增目录 + `meta.ts`，不跑 codegen，不改共享表。

**测试影响**：`tests/shell/page-archetypes.test.ts` 依赖 `componentRegistry` 的键覆盖 `PAGE_ARCHETYPES`。`archetype` 进 `meta.ts` 后该表与分析一起删除（见 5.6）。

**vitest 前置**：`vitest.config.ts` 现为独立配置、**没有 `plugins`**，而 `import.meta.glob` 由 Vite 的 `importMetaGlob` 插件在 transform 阶段展开。S1 必须把 vitest 配置改为 `mergeConfig(viteConfig, …)`，否则全仓测试会因 glob 解析为空而集体失败（不是单个断言的问题）。类型侧 `src/vite-env.d.ts` 已 `/// <reference types="vite/client" />`，`tsc` 可见。

### 5.4 依赖方向（唯一合法方向）

```
app  ──▶  layout  ──▶  ui  ──▶  runtime  ──▶  core  ──▶  spec
 │           │          │         │
 └───────────┴──────────┴──▶ modules ─┘
```

强制规则（dep-cruiser）：

| 规则 | 内容 |
|---|---|
| `no-upward` | `spec` / `core` / `runtime` / `ui` / `layout` 不得 import 上层 |
| `no-app-from-below` | 仅 `app` 可 import `app` |
| `no-modules-from-core` | `core` 及以下不得 import `modules` |
| `no-cross-module-deep` | 跨域只能走目标模块的 `index.ts`，禁止深层 import |
| `no-barrel-cycle` | 检出任何循环依赖即失败 |
| `no-refinedev` | 移除完成后禁止再 import `@/refinedev/*` |
| `registry-only-window` | `runtime` 仅 `registry.ts` 可见 `modules/**/meta.ts`，其余一律禁止 |
| `meta-thin` | `modules/**/meta.ts` 只允许 import `core/page-meta` |

**类型跨层**：只允许 `import type` 跨层取类型，且类型必须落在 `core`（不在 `ui`）。本轮具体要求：`PageArchetype` 从 `ui/skeletons.tsx` 下沉到 `core/page-meta.ts`，否则 `runtime/page-archetypes.ts` 会形成 `runtime → ui` 反向依赖。

### 5.5 层间契约

| 层 | 可以 import | 禁止 |
|---|---|---|
| `spec` | 无 | 全部 |
| `core` | `spec` | `modules` `runtime` `ui` `layout` `app` |
| `runtime` | `core` `spec`；仅 `registry.ts` 可 import `modules/**/meta.ts` | 其余 `modules`、`ui`、`layout`、`app` |
| `ui` | `core` `spec` | `modules` `runtime` `layout` `app` |
| `layout` | `ui` `runtime` `core` `spec` | `modules` `app` |
| `modules` | `ui` `runtime` `core` `spec` + 其他模块的 `index.ts` | `app` `layout` |
| `app` | 全部 | — |

`modules` 不得 import `layout`。**这一条现在有两处既存违反，必须随迁移一并解决：**

1. `pages/crud/toolbar-actions.ts` 从 `layout/compact` 取 `OverflowAction`。
2. `layout/compact/` 的 5 个组件（`ActionOverflow` `FilterSurface` `OverlayShell` `ResourceListBody` `useCompactLayout`）被 CRUD 页直接使用。

处置：**整个 `layout/compact/` 搬到 `ui/compact/`**（它们是 UI 原语，不是应用外壳），`layout` 与 `modules` 都改为从 `ui` 取。这是 1 次目录搬迁，不是 6 处例外。

### 5.6 层内归属

`core/`：

```
core/
  page-meta.ts          PageMeta / PageArchetype 类型
  http/                 client.ts errors.ts idempotency.ts
  auth/                 provider.ts identity.ts session-hint.ts webauthn-browser.ts
  access/               access.ts
  menu/                 model.ts runtime.ts
  resources/            derive.ts meta-types.ts overrides.ts runtime.ts saved-views.ts schema-drift.ts capabilities.ts
  query/                keys.ts filters.ts list-filters.ts policies.ts pro-table.ts resource-keys.ts client.ts list-views.ts
  crud/                 见 5.8
  i18n/                 见 5.7
  platform/             format.ts browser.ts permissions.ts dialogs.ts table-ux.ts types.ts
```

`PAGE_ARCHETYPES` 这张 40 条手写表删除，改为 `meta.archetype`；`runtime/page-archetypes.ts` 保留一个读表函数：

```ts
export function pageArchetype(key: string): PageArchetype {
  return pages.get(key)?.archetype ?? "table";
}
```

遗留文件归属：

| 现文件 | 目标 |
|---|---|
| `admin/index.ts`（271 行 barrel） | 收窄为 `core/index.ts`，只导出 ≥5 个调用方的符号 |
| `admin/capabilities.ts` | `core/resources/capabilities.ts` |
| `admin/slots/SlotRenderer.tsx` | `ui/SlotRenderer.tsx` |
| `i18n/LanguageSwitcher.tsx` | `ui/LanguageSwitcher.tsx` |
| `i18n/refine.ts` | 删除（S4） |
| `list-views.ts` | `core/query/list-views.ts`（client 改从 `core/http` 取） |
| `list-views-bar.tsx` | `ui/list-views-bar.tsx` |
| `schema-drift-state.ts` | 并入 `core/resources/schema-drift-context.tsx`（含 React context，故带 `-context` 后缀） |
| `api-types.ts` | `spec/api-types.ts`（`scripts/openapi-types.mjs` 输出路径同步改） |
| `shell/page-archetypes.ts` | `runtime/page-archetypes.ts`（表删除，只留函数） |
| `shell/manifest.ts` | `runtime/manifest.ts`（逻辑不变） |

**`core/index.ts` 必须删掉 `./modules/storage` 那 20 个导出**，否则 `core → modules` 直接违反规则。`modules/ops/files/page.tsx` 与 `modules/infra/storage/*` 改为从 `@/modules/infra/storage` 深 import。

### 5.7 i18n

```
core/i18n/
  index.ts              i18next init + 语言切换
  bundles.ts            translateBundle
  locales/en/{common,system,monitor,ops,infra,biz,ai}.ts
  locales/zh/{...}.ts
  locales/index.ts      合并为单一扁平对象，按 locale 导出
```

**决定：保持单 namespace（`translation`），只做物理拆分。**

```ts
resources: {
  en: { translation: mergedEn },
  zh: { translation: mergedZh },
}
```

理由：改成多 namespace 会让全仓 `t("menu.system.users")` 全部改成 `t("system:menu.users")`，工作量差一个数量级，收益只在按需加载——而后台的语言包本来就在主 chunk 里。物理拆分已经解决"两个 1900 行文件"的可维护性问题，且 `Dict = typeof zh` 的类型根、`dictionaries[locale]` 的消费方式、`tests/admin/i18n-coverage.test.ts` 的逐键深查全部保持可用。

`check-admin-frontends.mjs` 的 i18n 比对（`:593-605`）改为"先合并再对拍"，判定规则不变。

### 5.8 CRUD 引擎

现状 `crud-page.tsx` 1820 行，`CrudPage` 单函数占 685–1878 行（约 1190 行），另有 18 个内部函数/组件。

拆分目标：

```
core/crud/
  use-crud-list.ts        列表查询、分页、筛选、排序、选中
  use-crud-mutation.ts    新增/编辑/删除/批量/导入导出，含幂等键
  columns.ts              列定义与可见性
  table.tsx               ProTable 装配
  toolbar.tsx             工具栏 + 溢出动作
  drawer.tsx              表单抽屉
  detail.tsx              详情抽屉 + 审计时间线
  fields/                 text / number / select / async-select / switch /
                          permission-code / permission-codes / menu-tree / relation
```

页面保留 3–10 行组装；差异写在页面自己的 `columns.ts`。

**消费者共 14 个页面**（均已核实）：`users` `roles` `depts` `dicts` `params` `orders` + crm 5 个 + `mall` `distribution` `affiliate`。后三个虽在 `admin/modules/` 下，但确实各自 `import { CrudModalPage }`，按同一模式迁移。

### 5.9 移除 Refine 后的守卫

```
app/
  router.tsx                createBrowserRouter：/login + /*（RequireAuth 包裹）
  auth/
    auth-provider.tsx       TanStack Query ["identity"] → /auth/me；login / logout / refetch
    session-loss.ts         handleUnauthorized()
    require-auth.tsx        加载中骨架 → 401 跳 /login
  document-title.ts         替代 DocumentTitleHandler
  before-leave.ts           替代 UnsavedChangesNotifier
```

**必须显式接线 `setUnauthorizedHandler`（D5）。** 现状没有任何调用点，替换 Refine 是修它的时机：

```ts
// app/auth/session-loss.ts
export function handleUnauthorized() {
  clearSessionHint();            // core/auth/session-hint
  clearQueryCache();             // runtime/query-cache
  queryClient.clear();
  client.resetUnauthorizedLatch();
  router.navigate("/login", { replace: true });
}
```

在 `auth-provider.tsx` 挂载时 `client.setUnauthorizedHandler(handleUnauthorized)`，卸载时置 `undefined`。`client.ts` 内部已有 latch（`notifyUnauthorized` 只触发一次），无需额外防抖。

**登录成功的副作用同样不能丢**（现在散在 `forge-provider.ts:120-123`）：`markSessionHint()`、`syncLocale()`（调 `/auth/locale`，i18n 与 auth 的耦合点）、`redirectTo: "/dashboard"`。

**登出的副作用**（`forge-provider.ts:127-128、143-144`）：`clearSessionHint()` + `clearQueryCache()`。

**401 分支的三件套**（`forge-provider.ts:156-163`）：`clearSessionHint()` + `clearQueryCache()` + `authApi.invalidateMe()`。

`@refinedev/antd` **整包删除**（除 `useNotificationProvider` 外无其他消费者，且后者只被 `App.tsx:55` 引用），连带删掉 `App.tsx:31` 的 `@refinedev/antd/dist/reset.css`。通知统一走 antd `App.useApp()`（页面现在就是这么用的）。

`DocumentTitleHandler` 的标题来源改为菜单 `title_i18n` 解析（`resolveI18n`），不再需要 `.replace(/\bRefine\b/g, "Forge")`。

---

### 5.10 性能预算与已知热点

**实测基线（2026-12-10 构建）**：JS 总量 5,723,931 字节 / 57 chunk；主包 `index-*.js` 2,286,608 字节（gzip 699 kB）；`ri` 图标全集 1,041,519 字节、`lucide` 727 kB；首次路由估算 ≈ **1.18 MB gzip**。

| 热点 | 证据 | 处置 |
|---|---|---|
| 两套完整图标库为约 40 个菜单图标下载 1.77 MB | `components/icon.tsx:33-41` + `icon-collections.ts:17-18` | 构建期图标子集（Rust 种子有 52 处 `icon: Some("ri:…")`），完整包只给 icon picker |
| 窗口聚焦触发全 tab 批量重取 | `shell/query-client.ts:9-15` 缺 `refetchOnWindowFocus` / `refetchOnReconnect` | 显式关闭；需要实时的页面自己 `usePolling` |
| `gcTime: Infinity` 使分页历史永不回收 | `query-client.ts:13`、`policies.ts:7-15`、`resource-keys.ts` 每页新 key | 有限 `gcTime` + 翻页时回收旧 key |
| tab 切换整棵 ProLayout 重渲染 | `tab-context.tsx:325-352` 的 value 含 `location.pathname`；`AdminLayout.tsx:245-369` 8 个内联 render prop | 拆 `TabActivePathContext` + memo 化 |
| keep-alive 无运行时限流 | `tab-context.tsx:64` 的 `MAX_RESTORED_TABS` 只管恢复 | 运行上限 + LRU 驱逐 |
| `admin-schema.json` 233 KB 进初始包并在模块顶层 `deriveResources` | `admin/shell/resources.ts:2,148` | 惰性求值；checksum 拆到独立文件 |
| 表格无虚拟化、页大小可到 100、`onCell` 重复查 i18n | `crud-page.tsx:1469,1482,978` | 收紧页大小；复用标签；必要时开 `virtual` |

**预算（相对基线，不锁绝对值）**：图标相关 chunk ≤ 60 kB gzip；首次路由 gzip ≤ 基线 75%；主 chunk ≤ 基线 90%。超预算 CI 失败。

**明确不改的三处**（已做对）：查询策略分层 `policies.ts`；`usePolling` + `usePageVisible` 的隐藏停表；CRUD 列定义与 context value 的 `useMemo`。

---

### 5.11 设计系统契约

**唯一数值真源**是 `src/styles/tokens.css`；`main.tsx` 的 `ConfigProvider` theme 必须与之逐项相等（圆角、控件高度、字号），不一致即门禁失败。

| 刻度 | 允许值 |
|---|---|
| Space | 0 / 4 / 8 / 12 / 16 / 20 / 24 / 32，外加 1px 发丝线 |
| Radius | 3 / 4 / 8 / 12 / pill（**4 与 AntD `borderRadius` 对齐**，原 5px 无对应组件） |
| Type | 12 / 13 / 14 / 16 / 20 / 24（12 为下限） |
| Control height | 24 / 32 / 40 |
| Weight | 400 / 500 / 600 / 700（**禁 650**，中文字体下不生效） |
| Line-height | 1.2 / 1.35 / 1.5 / 1.65 |
| Focus | 唯一 `0 0 0 2px var(--fa-primary)` |
| Elevation | card / pop / modal 三级，禁裸 `box-shadow` |

**当前实测基线**：设计健康度 **24/40（Acceptable）**，其中"一致性与标准"仅 1 分——667 处裸 `px`（256 处为 spacing）、token 采用率 `admin-page.css` 100% ↔ `shell.css` 14% ↔ `storage-policy.css` 0%、6 种焦点环、3 套空状态、`font-weight:650` 28 处。认知负荷 8 项中失败 3 项。

**机械门禁 11 条**（`check:design`，先 warn + 基线，清零后转 error）：spacing/字号/圆角/字重只走 token；色值字面量只允许出现在 `tokens.css`；焦点环唯一；禁 `var(--ant-`；token ↔ theme 逐项相等；页面必须用 `AdminPage` 或 `AdminState`；同 toolbar 内 primary ≤ 1；禁对 `width/height/padding/margin` 做 transition。

**明确的非目标**：不引入 webfont、不改 `DIALOG_WIDTHS`、不改表格密度（40/44/13/12）、不改暗色单点真源架构（20 个 CSS 文件里 `[data-theme="dark"]` 保持 0 次）。

---

## 6. 迁移顺序

**阶段绿的定义**（S0–S6）：

```
npx tsc --noEmit                         退出码 0
npx vitest run                           全绿
node scripts/check-admin-frontends.mjs   ADMIN FRONTENDS OK.
npx depcruise src --config .dependency-cruiser.cjs   违规数 ≤ S0 基线
```

dep-cruiser 在 S0–S6 用 `warn` + 基线比对（只禁止**新增**违规），S7 转 `error`。端到端**不在**阶段门槛内（需起栈，见 §7）。

**S0 基线**
1. 加 `dependency-cruiser`，规则设 `warn`，生成基线报告存档。
2. 记录 `vitest` 与 `check-admin-frontends` 的当前输出作为对照。

**S1 装配层（不含 registry）**
3. 根目录文件分两处落：装配（`main.tsx` `App.tsx` `forge-provider.ts`）→ `app/`；被下层消费的共享状态与服务（`forge-client.ts` `session.ts` `*-context.tsx` `schema-drift-context.tsx`）→ `runtime/`。全塞进 `app/` 会立刻产生 56 条 `modules/layout → app` 反向依赖。
4. `api-types.ts` → `spec/`；`list-views*.ts` 按 5.6 归属表落位。
5. `vitest.config.ts` 改为 `mergeConfig(viteConfig, …)`，先加一个 `import.meta.glob` 冒烟测试证明 transform 生效。
6. **`registry.tsx` 不动**（仍由生成器写、仍在 `src/` 根）。理由：此时 `shell/prefetch.ts`、`menu-context.tsx`、`shell/manifest.ts` 三个消费方还没搬，提前把它移进 `app/` 会立刻构成 `shell → app` 违规。它随 S2 一起走。

**S2 `core` / `runtime` / `ui` / `layout`**
7. `admin/{http,auth,access,menu,resources,query,i18n}` → `core/*`；`admin/shell/*` → `core/platform/*`。
8. `src/shell/*` → `runtime/*`；`components/*` → `ui/*`；`layout/compact/*` → `ui/compact/*`。
9. `core/page-meta.ts` 定义 `PageMeta` / `PageArchetype`；`ui/skeletons.tsx` 改为从 `core` 取类型。
10. 打断 barrel 环：`core/index.ts` 收窄，15 处反向 import 改深 import，删 `./modules/storage` 导出。
11. 此时才把 `registry.tsx` → `runtime/registry.ts`（内容仍是生成版 + 一个 re-export），生成器路径同步。

**S3 页面搬家 + registry 切换**
12. `admin/modules/**` 与 `pages/**` 合并进 `modules/<域>/<页>/`，每页新建 `meta.ts` + `page.tsx`（`page.tsx` 多数只是把原组件改名导出）。
13. 切换 `runtime/registry.ts` 为 5.3 的 glob 实现；生成器改为输出 `spec/active-keys.ts` 并删除 `IMPORT_CATALOG`。
14. 更新 `check-admin-frontends.mjs`：改读 `modules/**/meta.ts` 取键集合，删 `PAGE_ALLOWLIST` / `FEATURE_GATED_KEYS`。
15. **同步更新测试路径引用**（这一步必须属于 S3，否则阶段不能全绿）：
    - `tests/pages/page-states.matrix.test.ts`（13 条硬编码路径）
    - `tests/pages/permission-actions.matrix.test.ts`（5 条）
    - `tests/pages/files-upload.test.tsx:257-258`（`readFileSync` 绝对路径）
    - 其余约 30 处 `import … from "../../src/pages/x"` / `"../../src/admin/modules/x"`
16. 按域分批提交（system → monitor → ops → infra → biz → member）。

**S4 移除 Refine**
17. 按 5.9 建 `app/auth`（含 `setUnauthorizedHandler` 接线与三处副作用）。
18. 改 5 处源码引用；删 `i18n/refine.ts`；删 3 个 `@refinedev/*` 依赖与 reset.css。
19. 改 6 处测试引用与 4 个 render wrapper；**先补 `tests/app/auth-guard.test.tsx` 作为对照**（该文件现在不存在，必须作为 S4 的显式任务，而不是一句"先存档"）。
20. dep-cruiser 开 `no-refinedev`。

**S5 拆 CRUD**
21. 按 5.8 拆 `core/crud/*`，保留 `<CrudPageLayout>` 薄编排。
22. 14 个页面改为自行组装。
23. 对应页面测试同步调整。

**S6 i18n 物理拆分**
24. 两个 1900 行 TS → 7 个模块 × 2 语言，`locales/index.ts` 合并为单 namespace。
25. 门禁 i18n 比对改为"合并后对拍"。

**S7 收口**
26. dep-cruiser `warn` → `error`，纳入 CI。
27. 删 `check-admin-frontends.mjs` 中被 dep-cruiser 覆盖的规则。
28. 更新 `DESIGN.md` §Directory、`AGENTS.md` 前端条目、`docs/FRONTENDS.md`。

---

## 7. 验收

| 项 | 判据 |
|---|---|
| 类型 | `npx tsc --noEmit` 退出码 0 |
| 单测 | `npx vitest run` 全绿，测试文件数不低于 87 |
| 契约门禁 | `node scripts/check-admin-frontends.mjs` 输出 `ADMIN FRONTENDS OK.` |
| 依赖图 | `npx depcruise src --config .dependency-cruiser.cjs` 0 error |
| 环 | 同上，`no-circular` 0 命中 |
| 结构断言 | `src/pages` `src/admin` `src/shell` `src/components` 不存在；`@refinedev` 0 引用 |
| 页面数 | `modules/**/meta.ts` 恰好 44 个（40 现有键 + 4 feature-gated） |
| feature-gate | schema 不含 `mall.order` 时，`componentRegistry["biz.mall"]` 为 `undefined`，菜单不出现该项 |

**端到端**（人工，非阶段门槛）：

```
cd apps/forge-admin/web
node scripts/ui-golden-path.mjs    # 需 dev-admin-stack：API :3020 + SPA :5180 + Chromium
node scripts/ui-check.mjs
```

脚本在 `apps/forge-admin/web/scripts/` 下，**不在仓根**；或直接跑 `scripts/e2e-admin.ps1`。S3 与 S4 结束时各跑一次并留证。

**反向检查**：在 `modules/system/users/page.tsx` 里 `import "@/runtime/registry"` 必须被 dep-cruiser 拒绝——证明门禁真的在工作。

---

## 8. Not Doing

- 不抽 `packages/` workspace，不引入 Turborepo/Nx。
- 不换 UI 库、不换 query 库、不引入 Redux/Zustand。
- 不重写任何页面的 DOM 结构或样式 token。
- 不改后端 `component_key` 命名，不为"好看"重命名键。
- 不迁移到 TanStack Router / Next.js / RSC。
- 不做微前端、不做模块联邦。
- 不引入 Storybook、不补视觉回归基线。
- 不把 i18n 改成多 namespace（见 5.7 理由）。
- 不动 `apps/forge-admin/server` 与 `crates/`。

---

## 9. 留给实施者的决定

1. `core/crud` 各 hook 的签名与返回值形状（`useCrudList` 返回 query 对象还是解构值）。
2. `AdminPage` / `AdminState` 是否继续作为 `ui/` 的页面骨架，还是被 `layout` 吸收。
3. S3 内按域搬家的具体批次切分。
4. `core/platform/types.ts`（6049 字节共享类型）是否按域拆到各模块 `types.ts`。
5. i18n 的 7 个分片边界是否需要按业务再细分。

---

## 10. 风险

| 风险 | 影响 | 缓解 |
|---|---|---|
| S3 一次改动 100+ 文件 | review 失效 | 按域分 6 次提交，每次只搬一个域 |
| Refine 移除后守卫语义漂移 | 登录回跳失效 / 401 静默失败 | S4 前先写 `tests/app/auth-guard.test.tsx` 对照；`setUnauthorizedHandler` 接线作为显式验收项 |
| `import.meta.glob` 在 vitest 下解析为空 | 全仓测试集体失败 | S1 先改 `mergeConfig`，加冒烟测试，再动任何 registry |
| 生成器覆盖手写的 registry | S3 后一跑 codegen 就回滚 | 生成器与 registry 同一次提交内改造，`check-admin-frontends` 增加"`src/registry.tsx` 不存在"断言 |
| i18n 搬迁丢失文案 | 界面出现原始键 | 合并式拆分（单 namespace）+ 合并后对拍，不做键改名 |
| `crud-page` 拆分引入行为回归 | 列表/表单交互异常 | 拆前把 12 个 CRUD 测试跑一遍存档，拆后逐页对照 |
| dep-cruiser 误报既有结构 | CI 长期红 | warn + 基线，S7 才转 error |

---

## 11. 参照结论（备查）

三个对照项目的目录之所以不同，根因是**路由范式不同**：

- 它们：后端下发 `{path, component}`，`component` 是文件路径，`import.meta.glob('./views/**')` 直接命中 → 必须有扁平可猜的 `views/`。
- 本项目：后端下发 `component_key`，必须先查表 → 页面树天然是键驱动。

因此**不照搬 `views/` 结构**。值得借鉴的只有两条：域内 page/api/model 同目录；新人 10 秒内能猜到页面位置。本设计两条都满足，且保留了对方没有的 schema 校验和与页面↔OpenAPI 矩阵门禁。

---

## 12. 复查处置记录

`builder-check` 对 v1 提出 12 条，逐条处置如下。

| # | 发现 | 处置 |
|---|---|---|
| 1 | 生成器无条件重写 `registry.tsx`，与 glob 方案死锁 | **成立**。改为"生成器只出 `active-keys.ts`"，见 5.3 |
| 2 | `PageMeta` 缺 `archetype`，`PAGE_ARCHETYPES` 40 条表无处安放 | **成立**。`archetype` 进 `meta.ts`，表删除，见 5.6 |
| 3 | feature-gate 语义会反转（glob 全量 vs schema 激活） | **成立且严重**。glob 结果按 `ACTIVE_COMPONENT_KEYS` 过滤，语义不变，见 5.3 |
| 4 | `setUnauthorizedHandler` 无调用点，401 通道是断的 | **成立**，且是现存功能缺陷。升为 D5，S4 显式接线，见 5.9 |
| 5 | S3 会打挂 12+ 测试的硬编码路径，但 §6 把测试调整放在 S5 | **成立**。测试路径同步纳入 S3 步骤 15 |
| 6 | `page-archetypes.ts` 归属未定；`core/index.ts` 保留 `./modules/storage` 会违反 `core → modules` | **成立**。类型下沉 `core`，导出删除，见 5.4 / 5.6 |
| 7 | vitest 未复用 vite 配置，glob 可能解析为空 | **成立**。S1 改 `mergeConfig` + 冒烟测试 |
| 8 | S1 搬 `registry.tsx` 会造成 `shell → app` 违规窗口 | **成立**。改为 S2 搬，见 S1 步骤 6 |
| 9 | e2e 脚本路径写错（在 `web/scripts/`，不在仓根） | **成立**，已修正 §7，并明确 e2e 不在阶段门槛内 |
| 10 | i18n 多 namespace 是未裁决岔路，工作量差一个数量级 | **成立**。裁决为单 namespace + 物理拆分，见 5.7 |
| 11 | mall/distribution/affiliate 不消费 `CrudModalPage` | **不成立**。三者均 `import { CrudModalPage }`（`OrderList.tsx:5`、`PlanList.tsx:1`、`SettlementList.tsx:1`），仍计入 14 个消费者 |
| 12 | `layout/compact` 涉及不止 `types` 一处 | **成立**。整目录搬 `ui/compact/`，见 5.5 |

未采纳的建议：无。第 11 条经核实为误报。
