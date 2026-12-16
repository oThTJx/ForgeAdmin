> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Admin 前端架构重构 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `executing-plans` (this session's catalog has no `subagent-driven-development`). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 `apps/forge-admin/web/src` 从"三处查同一页面 + 三张真值表 + 反向依赖"重构为"一页一目录、依赖单向、schema 只出激活键"，并在过程中修复未接线的 401 通道。

**Architecture:** 七层单向依赖 `app → layout → ui → runtime → core → spec`，`modules` 与 `ui/runtime/core` 平行。页面由 `modules/**/meta.ts` 自描述，`runtime/registry.ts` 用 `import.meta.glob` 聚合，再与生成物 `spec/active-keys.ts` 求交，保持 feature-gate 语义不变。Refine 移除，守卫与 401 兜底自建。

**Tech Stack:** React 19 / Vite 6 / TypeScript 5.7 / Ant Design 5 / TanStack Query 5 / react-router 7 / i18next / vitest 3 / dependency-cruiser

**Spec:** `docs/superpowers/specs/2026-12-10-admin-frontend-architecture-design.md`

## 命令基座（全局约束）

**所有命令一律在仓库根 `D:\wwwroot\base-admin` 执行。** 这是刻意的：从 `apps/forge-admin/web` 出发时，仓根是 `../../../`，很容易写错成 `../../`。

| 用途 | 命令 |
|---|---|
| 类型检查 | `pnpm --pm-on-fail=ignore --filter forge-admin-web exec tsc --noEmit` |
| 单测 | `$env:NODE_OPTIONS="--max-old-space-size=6144"; pnpm --pm-on-fail=ignore --filter forge-admin-web exec vitest run --maxWorkers=4` |
| 依赖图 | `pnpm --pm-on-fail=ignore --filter forge-admin-web exec depcruise src --config .dependency-cruiser.cjs` |
| 契约门禁 | `node scripts/check-admin-frontends.mjs` |
| 前端隔离 | `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-frontend-isolation.ps1` |
| 仓库规范 | `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-standards.ps1` |
| 构建 | `pnpm --pm-on-fail=ignore --filter forge-admin-web build` |
| 装/卸依赖 | `pnpm --pm-on-fail=ignore --filter forge-admin-web add -D <pkg>` / `remove <pkg>` |

> `--pm-on-fail=ignore` 是必需的：本机 corepack 按 `packageManager: pnpm@11.22.0` 校验，实际 pnpm 为 11.28.5，不加这个参数所有 pnpm 命令都会以 `This project is configured to use 11.22.0 of pnpm` 失败。若能对齐版本，可去掉该参数。

- 包管理器是 **pnpm**（`package.json` 的 `packageManager: pnpm@11.22.0`，`pnpm-workspace.yaml` 只含 `apps/forge-admin/web`）。**禁止 `npm i`**，否则会生成第二把锁并让 `ci.sh:156` 的 `pnpm install --frozen-lockfile` 失败。提交 `pnpm-lock.yaml`，不是 `package-lock.json`。
- 单包，不引入 `packages/` workspace、Turborepo、Nx。
- 不换 UI 库、不换 query 库、不引入 Redux/Zustand。
- 不改后端契约：`admin-schema.json` 结构、`component_key` 取值、OpenAPI 均不动。
- 不改任何页面的视觉、交互、文案。
- `component_key` 的**存在性仍由 schema 决定**：feature-gated 页面文件常驻，注册项按 `spec/active-keys.ts` 出现。
- 跨目录 import 用 `@/` 别名；同目录内用相对路径。
- 命名：组件 `PascalCase.tsx`，非组件模块 `kebab-case.ts`，目录 `kebab-case`。
- **提交一律用显式路径**，禁止 `git add -A`。

**阶段门槛**（S0–S6 每阶段结束全部满足）：

```
pnpm --filter forge-admin-web exec tsc --noEmit
pnpm --filter forge-admin-web exec vitest run
pnpm --filter forge-admin-web exec depcruise src --config .dependency-cruiser.cjs   # 违规数 ≤ 基线
node scripts/check-admin-frontends.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-frontend-isolation.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-standards.ps1
```

端到端（`ui-golden-path.mjs` / `ui-check.mjs`，在 `apps/forge-admin/web/scripts/`）**不属于**阶段门槛，只在 S3、S4 结束人工各跑一次并留证。

## Review Focus

以下六类输入/条件，spec 隐含要求正确但没有任务天然会测到，各自在所属任务里补测试：

1. **会话中途任意请求 401** —— 期望：一次清空身份与缓存并跳 `/login`，不重复弹跳。→ Task 22（`tests/app/session-loss.test.tsx`）
2. **schema 未激活的 feature-gated 键** —— 期望：`componentRegistry[key]` 为 `undefined`，菜单不出现该项。→ Task 12（动态取值，不硬编码 `biz.mall`）
3. **两个 `meta.ts` 声明同一个 `key`** —— 期望：模块加载期抛错，不静默覆盖。→ Task 12（`buildPages` 纯函数）
4. **glob 声明数与 schema 激活数** —— 期望：`declared.size === 44`、`pages.size === 40`（当前 schema）。→ Task 12
5. **页面 chunk 加载失败后的重试** —— 期望：`retryComponent` 后重新加载成功。→ Task 12
6. **深链直接访问，菜单未返回** —— 期望：`pages`/`componentRegistry` 是纯模块级产物，不依赖 `MenuProvider`。→ Task 12（不渲染菜单即可断言）

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| 三个门禁脚本硬编码旧路径（`src/registry.tsx`、`src/admin`、`src/shell/manifest.ts`、`src/pages`、`src/admin/shell/i18n`） | High | 各自在对应任务的 Files 里显式列出，并与搬动同提交 |
| S3 一次改动 100+ 文件 | Med | 44 个 meta 骨架一次原子提交，随后按 6 个域分别提交 |
| Refine 移除后守卫语义漂移 | High | Task 21 先在**删除前**写对照测试锁定当前行为 |
| `import.meta.glob` 在 vitest 下解析为空 | High | Task 3 先改 `mergeConfig` 并加冒烟测试，早于任何 registry 改动 |
| 生成器在 Task 7–20 之间仍会覆盖 `runtime/registry.ts` | Med | 显式写"该窗口内禁止手改该文件"，Task 20 一次性切换 |
| `crud-page` 拆分引入交互回归 | Med | Task 24 前存档 12 个 CRUD 测试，Task 27 逐页对照 |
| 本机无 dev-admin-stack，e2e 无法验证 | Med | 若无法起栈，显式记录"e2e 未验证"，不得宣称通过 |

| `destroyOnClose`/Activity 保活导致的内存增长 | Med | Task P5 加运行时限流与 LRU 驱逐 |
| 性能修复改在搬迁前的位置，搬家时被覆盖 | Med | P2–P4 放在 Task 1 之后、Task 2 之前；后续搬家按文件走，改动随文件移动 |

## Open Questions

None.

---

## 阶段总览

| 阶段 | 任务 | 产出 |
|---|---|---|
| S0 | 1 | dep-cruiser + 基线比较机制 |
| S1 | 2–4 | `app/` 装配层、vitest glob 可用 |
| S2 | 5–9 | `core/` `runtime/` `ui/` 成形，barrel 环断开 |
| S3 | 10–20 | 44 个页面目录、registry glob 化、旧目录消失 |
| S4 | 21–23 | Refine 移除、401 接线 |
| S5 | 24–27 | CRUD 引擎拆分 |
| S6 | 28–29 | i18n 物理拆分 |
| S7 | 30 | 门禁转 error、文档收口 |
| S8 | P1–P10 | 加载性能、缓存与重渲染：基线、低成本修复、结构性治理、预算门禁 |
| S9 | R1–R9 | 交互响应与输入性能：流式输出、搜索调度、表格单元格、交互预算 |
| S10 | D0–D12 | 设计系统一致性：token 契约、暗色、焦点环、间距、字号、状态、按钮、可访问性 |

**S8 的执行时机不是"最后"**，见文末"性能阶段"开头的排序说明。

---

# S0 基线

### Task 1: dep-cruiser + 基线比较机制

**Files:**
- Create: `apps/forge-admin/web/.dependency-cruiser.cjs`
- Create: `apps/forge-admin/web/scripts/check-layers.mjs`
- Modify: `apps/forge-admin/web/package.json`（devDependencies + `check:layers`）
- Create: `docs/superpowers/baselines/2026-12-10-frontend-depcruise-baseline.json`

**Interfaces:**
- Consumes: 无
- Produces: `pnpm --filter forge-admin-web run check:layers` 在违规数超过基线时退 1；规则名与 spec §5.4 对齐

- [ ] **Step 1: 写 `.dependency-cruiser.cjs`**

全部 `severity: "warn"`（Task 30 转 error）。十条规则：

```js
/** @type {import('dependency-cruiser').IConfiguration} */
module.exports = {
  forbidden: [
    { name: "no-circular", severity: "warn", from: {}, to: { circular: true } },
    { name: "no-app-from-below", severity: "warn", from: { pathNot: "^src/app/" }, to: { path: "^src/app/" } },
    { name: "spec-no-outbound", severity: "warn", from: { path: "^src/spec/" }, to: { pathNot: "^src/spec/" } },
    { name: "core-no-above", severity: "warn", from: { path: "^src/core/" }, to: { path: "^src/(modules|runtime|ui|layout|app)/" } },
    { name: "runtime-no-above", severity: "warn", from: { path: "^src/runtime/" }, to: { path: "^src/(ui|layout|app)/" } },
    { name: "runtime-no-modules", severity: "warn", from: { path: "^src/runtime/", pathNot: "^src/runtime/registry\\.ts$" }, to: { path: "^src/modules/" } },
    { name: "meta-thin", severity: "warn", from: { path: "^src/modules/.*/meta\\.ts$" }, to: { pathNot: "^src/core/page-meta\\.ts$" } },
    { name: "ui-no-above", severity: "warn", from: { path: "^src/ui/" }, to: { path: "^src/(modules|runtime|layout|app)/" } },
    { name: "layout-no-above", severity: "warn", from: { path: "^src/layout/" }, to: { path: "^src/(modules|app)/" } },
    { name: "modules-no-app-layout", severity: "warn", from: { path: "^src/modules/" }, to: { path: "^src/(app|layout)/" } },
    { name: "no-cross-module-deep", severity: "warn",
      from: { path: "^src/modules/([^/]+)/([^/]+)/", pathNot: "^src/modules/\\1/\\2/index\\.ts$" },
      to: { path: "^src/modules/([^/]+)/([^/]+)/" } },
  ],
  options: {
    doNotFollow: { path: "node_modules" },
    tsConfig: { fileName: "tsconfig.json" },
    exclude: { path: "^tests/" },
  },
};
```

`no-cross-module-deep` 的正则反向引用依赖 dep-cruiser 的 `pathNot` 语义；若实测不生效，降级为一条"`src/modules/*/*/page.tsx` 不得 import 其他 `src/modules/` 深层路径"的近似规则，并在文件里注明。

- [ ] **Step 2: 写基线比较脚本**

`scripts/check-layers.mjs`：跑 `depcruise src --config .dependency-cruiser.cjs --output-type json`，按 `name` 聚合违规条数，与基线 JSON 对比，任一规则条数上升则打印差额并 `process.exit(1)`。

- [ ] **Step 3: 记录基线**

```bash
pnpm --filter forge-admin-web add -D dependency-cruiser
pnpm --filter forge-admin-web run check:layers -- --write-baseline
```

Expected: 生成 `docs/superpowers/baselines/2026-12-10-frontend-depcruise-baseline.json`，退出码 0。

- [ ] **Step 4: 复核门槛**

```bash
pnpm --filter forge-admin-web exec tsc --noEmit
pnpm --filter forge-admin-web exec vitest run
node scripts/check-admin-frontends.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-frontend-isolation.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-standards.ps1
```

Expected: 全部通过（本任务未改产品代码）。

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/.dependency-cruiser.cjs apps/forge-admin/web/scripts/check-layers.mjs apps/forge-admin/web/package.json pnpm-lock.yaml docs/superpowers/baselines/2026-12-10-frontend-depcruise-baseline.json
git commit -m "chore(web): add dependency-cruiser with baseline-delta gate"
```

---

# S1 装配层

### Task 2: 建立 `app/` 并搬迁装配文件

**Files:**
- Create: `apps/forge-admin/web/src/app/`
- Move: `src/main.tsx` `src/App.tsx` `src/forge-provider.ts` → `src/app/`；`src/forge-client.ts` `src/session.ts` `src/theme-context.tsx` `src/tab-context.tsx` `src/menu-context.tsx` `src/schema-drift-context.tsx` → `src/runtime/`
  **为什么拆两处**：`layout/AdminLayout.tsx`、`components/*`、`admin/modules/**` 都在消费后 6 个；放进 `app/` 就是 56 条 `→ app` 反向依赖。`app/` 只保留纯装配，其余进 `runtime/` 才让 `layout → runtime`、`modules → runtime` 合法。
- Move: `src/pages/login.tsx` → `src/app/routes/login.tsx`（非菜单页，不参与 registry；`App.tsx` 的 import 同步改）
- Modify: `apps/forge-admin/web/index.html:18`（`/src/main.tsx` → `/src/app/main.tsx`）

**Interfaces:**
- Consumes: 无
- Produces: `@/runtime/forge-client`（`client`、`adminApi`）、`@/runtime/tab-context`（`TabProvider`、`useTabs`、`AppTab`）、`@/runtime/menu-context`（`MenuProvider`、`useMenus`）、`@/runtime/theme-context`、`@/runtime/schema-drift-context`、`@/runtime/session`、`@/app/forge-provider`

- [ ] **Step 1: 移动文件**

`git mv` 逐个移动。**不要**移动 `registry.tsx`、`list-views.ts`、`list-views-bar.tsx`、`api-types.ts`、`schema-drift-state.ts`。

`login.tsx` 必须一并搬走：它是唯一不在 registry 里的页面（`PAGE_ALLOWLIST` 成员），留在 `pages/` 会让 Task 20 的"删空 `src/pages`"失败。

- [ ] **Step 2: 按下表逐文件改 import**

一句"跨目录用 `@/`"不够——这几个文件搬完会立刻断：

| 文件 | 改前 | 改后 |
|---|---|---|
| `app/menu-context.tsx` | `./registry` | `@/registry` |
| `app/menu-context.tsx` | `./shell/menu-cache` | `@/shell/menu-cache` |
| `app/tab-context.tsx` | `./shell/prefetch` `./shell/query-cache` `./shell/tabs-ops` `./shell/tabs-meta` | 对应 `@/shell/*` |
| `runtime/tab-context.tsx` | `./forge-client` | `@/runtime/forge-client` |
| `app/schema-drift-context.tsx` | `./shell/manifest` | `@/shell/manifest` |
| `app/schema-drift-context.tsx` | `./schema-drift-state` | `@/schema-drift-state` |
| `app/forge-provider.ts` | `./admin/auth/session-hint` 等 `./admin/*` | `@/admin/*` |
| `app/forge-provider.ts` | `./shell/query-cache` | `@/shell/query-cache` |
| `app/main.tsx` | `./App` `./theme-context` | `./App` `@/runtime/theme-context` |
| `app/main.tsx` | `./i18n` `./styles.css` `./styles/theme-color` | `@/i18n` `@/styles.css` `@/styles/theme-color` |
| `app/routes/login.tsx` | `../i18n` `../forge-client` `../components/*` | `@/i18n` `@/app/forge-client` `@/ui/*` |

`@/registry` 与 `@/shell/*` 是过渡路径，Task 7 再统一改成 `@/runtime/*`。

- [ ] **Step 3: 验证**

```bash
pnpm --filter forge-admin-web exec tsc --noEmit
pnpm --filter forge-admin-web exec vitest run
```

Expected: 0 error、全绿。测试里若直接 `import "../../src/tab-context"`，同步改 `"@/app/tab-context"`。

- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/app apps/forge-admin/web/src/main.tsx apps/forge-admin/web/index.html
git commit -m "refactor(web): move app assembly files into src/app"
```

### Task 3: vitest 复用 vite 配置

**Files:**
- Modify: `apps/forge-admin/web/vitest.config.ts`
- Create: `apps/forge-admin/web/tests/app/glob-smoke.test.ts`

**Interfaces:**
- Consumes: 无
- Produces: vitest 走 Vite transform 管线，`import.meta.glob` 在测试中可用

- [ ] **Step 1: 改写配置（确定性写法，不留二选一）**

```ts
import { mergeConfig } from "vite";
import { defineConfig } from "vitest/config";
import viteConfig from "./vite.config";

export default mergeConfig(
  viteConfig,
  defineConfig({
    test: {
      environment: "jsdom",
      include: ["tests/**/*.{test,spec}.{ts,tsx}"],
      testTimeout: 30_000,
    },
  }),
);
```

`vite.config.ts` 已提供 `@` 别名与 `plugins: [react()]`，本文件不再重复定义。vitest 不启动 dev server，`viteConfig.server.proxy/port` 不生效。

- [ ] **Step 2: 写冒烟测试**

`tests/app/glob-smoke.test.ts` 断言 `import.meta.glob("../src/app/*.tsx", { eager: true })` 非空且含 `main.tsx`；同时断言 `import.meta.env.DEV` 为 `true`（证明走的是 Vite 的 transform，不是裸 Node）。

- [ ] **Step 3: 验证**

```bash
pnpm --filter forge-admin-web exec vitest run tests/app/glob-smoke.test.ts
pnpm --filter forge-admin-web exec vitest run
pnpm --filter forge-admin-web exec tsc --noEmit
```

- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/vitest.config.ts apps/forge-admin/web/tests/app/glob-smoke.test.ts
git commit -m "test(web): reuse vite config in vitest and smoke-test import.meta.glob"
```

### Task 4: `api-types.ts` 归入 `spec/`

**Files:**
- Move: `src/api-types.ts` → `src/spec/api-types.ts`
- Modify: `apps/forge-admin/web/scripts/openapi-types.mjs`、`apps/forge-admin/web/package.json` 的 `types:api`

**Interfaces:**
- Consumes: 无
- Produces: `@/spec/api-types` 路径稳定

- [ ] **Step 1: 移动并改引用**（`package.json:15` 的 `types:api` 参数同步改成 `src/spec/api-types.ts`）
- [ ] **Step 2: 验证**（tsc + vitest）
- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/src/spec/api-types.ts apps/forge-admin/web/scripts/openapi-types.mjs apps/forge-admin/web/package.json apps/forge-admin/web/src/api-types.ts
git commit -m "refactor(web): move generated api types under spec"
```

### Checkpoint: after Tasks 1–4

- [ ] 六项门槛全绿
- [ ] 人工确认：`index.html` 入口可加载、登录流程仍可用

---

# S2 `core` / `runtime` / `ui`

### Task 5: 搬迁 `admin/*` 到 `core/*`

**Files:**
- Move: `src/admin/{http,auth,access,menu,resources,query}` → `src/core/*`
- Move: `src/admin/capabilities.ts` → `src/core/resources/capabilities.ts`
- Move: `src/admin/slots/SlotRenderer.tsx` → `src/ui/SlotRenderer.tsx`
- Move: `src/list-views.ts` → `src/core/query/list-views.ts`
- Move: `src/i18n/index.ts` → `src/core/i18n/index.ts`（i18next 初始化）
- Merge: `src/schema-drift-state.ts` → `src/core/resources/schema-drift-context.tsx`（它是 React context，导出的是 context 而非纯函数，故文件名带 `-context`）
- **`src/admin/shell/*` 按下表逐个落位（不是整目录搬）**

| 现文件 | 目标 |
|---|---|
| `admin/shell/format.ts` `browser.ts` `permissions.ts` `dialogs.ts` `table-ux.ts` `types.ts` | `core/platform/` 同名 |
| `admin/shell/admin-api.ts` | `core/http/admin-api.ts` |
| `admin/shell/auth-api.ts` | `core/auth/auth-api.ts` |
| `admin/shell/webauthn-browser.ts` | `core/auth/webauthn-browser.ts` |
| `admin/shell/resources.ts` | `core/resources/resource-registry.ts` |
| `admin/shell/list-views.ts` | `core/query/saved-view-state.ts`（与根 `list-views.ts` 消歧，后者落 `core/query/list-views.ts`） |
| `admin/shell/i18n/{en-US,zh-CN,index}.ts` | `core/platform/i18n/` 同名（Task 28 再拆） |
| `admin/i18n/bundles.ts` | `core/i18n/bundles.ts` |

**Interfaces:**
- Consumes: `@/app/forge-client`
- Produces: `@/core/http/client`、`@/core/http/admin-api`、`@/core/auth/{provider,identity,auth-api}`、`@/core/menu/runtime`、`@/core/resources/{derive,resource-registry,schema-drift-context}`、`@/core/query/{keys,list-views,saved-view-state}`、`@/core/i18n`（初始化 + `bundles`）、`@/core/platform/{format,browser,permissions,dialogs,table-ux,types}`

- [ ] **Step 1: 按上表移动**（`admin/index.ts` 暂时保留为 re-export 薄壳，Task 6 收窄）
- [ ] **Step 2: 全量改 import**（`@/admin/<sub>` → 新路径）
- [ ] **Step 3: 验证**（tsc + vitest + 两个 ps1 门禁仍绿）
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/core apps/forge-admin/web/src/ui/SlotRenderer.tsx
git commit -m "refactor(web): move admin platform modules into core"
```

### Task 6: 收窄 `core/index.ts`，打断 barrel 环

**Files:**
- Modify: `src/admin/index.ts` → `src/core/index.ts`（裁剪）
- Modify: **全部 51 个 `from "@/admin"` 消费方**
- Delete: `core/index.ts` 中 `export … from "./modules/storage"`（`admin/index.ts:224-246`，20 个符号）
- Modify: `scripts/check-frontend-isolation.ps1:24`（`src/admin/index.ts` → `src/core/index.ts`）

消费方分布（已核实）：`admin/modules` 15、`pages` 17、`layout` 9、根文件 8、`i18n` 1、`list-views.ts` 1。

**Interfaces:**
- Consumes: Task 5
- Produces: `@/core` barrel 只导出 ≥5 调用方的符号；storage 模型出口改为 `@/admin/modules/storage`（S3 后为 `@/modules/infra/storage`）

- [ ] **Step 1: 统计调用方**（每个导出符号数 `from "@/admin"` 的文件数，≥5 保留）
- [ ] **Step 2: 51 处改深 import**，四组都要动：`admin/modules/**`、`pages/**`、`layout/**`、`i18n/index.ts` + 根文件
- [ ] **Step 3: 删 storage 转发**，`pages/files.tsx` 与 `admin/modules/storage/*` 改深 import
- [ ] **Step 4: 验证**

```bash
pnpm --filter forge-admin-web exec depcruise src --config .dependency-cruiser.cjs
```

Expected: `no-circular` 不再命中 `admin/index.ts` ↔ `admin/modules/*`。tsc 退 0。

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/core apps/forge-admin/web/src/admin/index.ts scripts/check-frontend-isolation.ps1
git commit -m "refactor(web): narrow core barrel, break admin cycle, unify 51 import sites"
```

### Task 7: `runtime/` + registry 落位 + 门禁路径同步

**Files:**
- Move: `src/shell/*` → `src/runtime/*`（含 `page-archetypes.ts`，**表原样带走**；`list-surface.tsx` → `src/ui/`）
- Move: `src/registry.tsx` → `src/runtime/registry.ts`
- Move: `src/shell/manifest.ts` → `src/runtime/manifest.ts`
- Modify: `apps/forge-admin/web/scripts/generate-admin-spec.mjs:181`（`registryPath`）
- Modify: `scripts/check-admin-frontends.mjs:34`（`registry: "src/runtime/registry.ts"`）
- Modify: `scripts/check-standards.ps1:168`（`src/registry.tsx` → `src/runtime/registry.ts`）
- Modify: `scripts/check-frontend-isolation.ps1:22`（`src/shell/manifest.ts` → `src/runtime/manifest.ts`）
- Modify: `tests/spec/shell-manifests.test.ts`（`src/shell/manifest.ts` 路径 + registry import 路径）
- Modify: `tests/shell/page-archetypes.test.ts`（`../../src/registry` → `../../src/runtime/registry`）

**Interfaces:**
- Consumes: Task 5、Task 6
- Produces: `@/runtime/{lazy-page,registry,prefetch,query-client,query-cache,manifest,page-archetypes,tabs-*}`

> **Task 7–20 期间 `runtime/registry.ts` 仍由生成器产出。禁止手改该文件**；任何手工编辑都会被下一次 `pnpm generate:admin-spec` 覆盖。真正的切换在 Task 20。

> **Task 6 执行后发现：16 条循环依赖全部经过 `registry.tsx`，不是 barrel 环。** 真正的反向边只有三条：`runtime/menu-context.tsx:24`、`shell/prefetch.ts:1`、`shell/manifest.ts:2` 都静态 import 了 registry，而 registry 又 import 所有页面。所以 Task 7 必须额外来一步：
>
> **Step 0（新增）：把这三处改成注入。** `menu-context` 只要一个「componentKey 是否存在」的布尔查表，`manifest.ts` 只要 registry 的键集合，`prefetch.ts` 只要 preloaders 表。做法：`runtime/registry-handle.ts` 暴露 `installRegistry({ registry, preloaders })` 与只读查询函数，由 `app/main.tsx` 在 bootstrap 时注入；三个消费方改调查询函数，不再 import registry。做完后 `no-circular` 应从 16 降到 0。

- [ ] **Step 1: 移动并改 import**（`@/shell/*` → `@/runtime/*`，`@/registry` → `@/runtime/registry`）
- [ ] **Step 2: 改生成器路径并重跑**

```bash
node apps/forge-admin/web/scripts/generate-admin-spec.mjs
```

Expected: 输出 `generated …/runtime/registry.ts (40 keys; …)`；`src/registry.tsx` 不再生成。

- [ ] **Step 3: 同步四个门禁/测试文件**（见 Files）
- [ ] **Step 4: 验证**

```bash
pnpm --filter forge-admin-web exec tsc --noEmit
pnpm --filter forge-admin-web exec vitest run
node scripts/check-admin-frontends.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-frontend-isolation.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-standards.ps1
```

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/runtime apps/forge-admin/web/src/shell apps/forge-admin/web/scripts/generate-admin-spec.mjs scripts/check-admin-frontends.mjs scripts/check-standards.ps1 scripts/check-frontend-isolation.ps1 apps/forge-admin/web/tests
git commit -m "refactor(web): move shell runtime to runtime/, relocate registry and sync gate scripts"
```

### Task 8: `ui/` 成形

**Files:**
- Move: `src/components/*` → `src/ui/*`
- Move: `src/layout/compact/*` → `src/ui/compact/*`
- Move: `src/i18n/LanguageSwitcher.tsx` → `src/ui/LanguageSwitcher.tsx`
- Move: `src/list-views-bar.tsx` → `src/ui/list-views-bar.tsx`
- Modify: **3 个 compact 消费者**：`src/pages/crud-page.tsx:91`、`src/pages/menus/MenuFormDrawer.tsx:17`、`src/pages/crud/toolbar-actions.ts:1`
- Modify: `src/layout/*`（`AdminLayout` `CommandPalette` `HeaderActions` `NotificationBell` `SettingsDrawer` 的 `./compact`）
- Modify: `src/runtime/page-archetypes.ts`（`../components/skeletons` → `@/ui/skeletons`）

**Interfaces:**
- Consumes: Task 7
- Produces: `@/ui/compact`（`OverflowAction`、`ActionOverflow`、`FilterSurface`、`OverlayShell`、`ResourceListBody`、`useCompactLayout`）、`@/ui/AdminPage`、`@/ui/AdminState`、`@/ui/skeletons`

- [ ] **Step 1: 移动并改 9 处引用**（3 个 pages 消费者 + 5 个 layout + 1 个 runtime）
- [ ] **Step 2: 验证**

```bash
pnpm --filter forge-admin-web exec tsc --noEmit
pnpm --filter forge-admin-web exec vitest run
pnpm --filter forge-admin-web exec depcruise src --config .dependency-cruiser.cjs
```

Expected: `modules-no-app-layout` 不再因 `layout/compact` 命中。

- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/src/ui apps/forge-admin/web/src/components apps/forge-admin/web/src/layout apps/forge-admin/web/src/pages apps/forge-admin/web/src/runtime
git commit -m "refactor(web): move shared widgets and compact layout into ui"
```

### Task 9: `PageMeta` 类型 + `PageArchetype` 下沉

**Files:**
- Create: `src/core/page-meta.ts`
- Modify: `src/ui/skeletons.tsx`（`PageArchetype` 改从 `core` 引入）
- Modify: `src/runtime/page-archetypes.ts`（同上；**表保留**，Task 12 用完后才删）

**Interfaces:**
- Consumes: Task 8
- Produces:

```ts
// core/page-meta.ts
import type { ComponentType } from "react";
export type PageArchetype = "dashboard" | "table" | "form" | "settings" | "chat";
export type PageMeta = {
  key: string;
  archetype: PageArchetype;
  load: () => Promise<{ default: ComponentType }>;
};
```

- [ ] **Step 1: 写类型**
- [ ] **Step 2: 两处改类型来源，内容不动**
- [ ] **Step 3: 验证**（tsc + vitest）
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/core/page-meta.ts apps/forge-admin/web/src/ui/skeletons.tsx apps/forge-admin/web/src/runtime/page-archetypes.ts
git commit -m "refactor(web): define PageMeta and sink PageArchetype into core"
```

### Checkpoint: after Tasks 5–9

- [ ] 六项门槛全绿
- [ ] `src/admin` 只剩 `modules/` 与薄壳 `index.ts`
- [ ] 人工确认：侧边栏、多页签、主题、语言切换仍工作

---

# S3 页面搬家与 registry 切换

### Task 10: 生成器只出激活键

**Files:**
- Modify: `apps/forge-admin/web/scripts/generate-admin-spec.mjs`（删 `IMPORT_CATALOG:184-326` 与 registry 输出 `:442-469`）
- Create: `src/spec/active-keys.ts`（生成物）

**Interfaces:**
- Consumes: Task 7
- Produces: `export const ACTIVE_COMPONENT_KEYS: readonly string[]`

> `biz.distribution.commission` 在 `IMPORT_CATALOG:317` 里存在，但 schema 的 31 个资源中没有它、当前 40 键里也没有。删掉后它的 `CommissionTab` 自然成为 distribution 页面内部组件，**不是** registry 条目。无需补 schema。

- [ ] **Step 1: 保留 `SHELL_KEYS ∪ schema.component_key ∪ RESOURCE_COMPONENT_MAP ∪ slots` 的激活计算，改输出 `src/spec/active-keys.ts`**
- [ ] **Step 2: 删除 `IMPORT_CATALOG` 与 registry 输出；`registryPath` 相关代码移除**
- [ ] **Step 3: 跑生成器**

```bash
node apps/forge-admin/web/scripts/generate-admin-spec.mjs
```

Expected: 输出 `src/spec/active-keys.ts`，内容为当前 40 个键。

- [ ] **Step 4: Commit**（此时 `runtime/registry.ts` 仍是上一次生成的静态文件，保持可用）

```bash
git add apps/forge-admin/web/scripts/generate-admin-spec.mjs apps/forge-admin/web/src/spec/active-keys.ts apps/forge-admin/web/src/runtime/registry.ts
git commit -m "chore(web): generator emits active component keys instead of a registry module"
```

### Task 11: 44 个页面目录骨架

**Files:**
- Create: `src/modules/**/meta.ts` × 44
- Create: `src/modules/**/page.tsx` × 44（再导出壳，指向旧实现）

**Interfaces:**
- Consumes: Task 9、Task 10
- Produces: 每个目录 `meta.ts` 导出 `default: PageMeta`；`page.tsx` 默认导出 `ComponentType`

- [ ] **Step 1: 写一次性脚手架脚本到系统临时目录**（不落 `scripts/`）

脚本读 spec §5.2 的映射表，生成 44 个目录。`archetype` 从 `src/runtime/page-archetypes.ts` 的 `PAGE_ARCHETYPES` 抄；**4 个 gate 键（`biz.mall`、`biz.distribution`、`biz.affiliate`、`ops.mcp`）表里没有，一律用 `"table"` 兜底**，并在 commit message 记录。

`page.tsx` 模板（按目录深度调整相对路径）：

```tsx
export { UsersPage as default } from "../../../pages/users";
```

- [ ] **Step 2: 验证骨架完整**

```bash
pnpm --filter forge-admin-web exec tsc --noEmit
```

Expected: 0 error。此时 44 个目录不被任何代码引用，`declared` 尚未建立。

- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/src/modules
git commit -m "refactor(web): scaffold 44 page modules with meta and re-export shells"
```

### Task 12: registry glob 化

**Files:**
- Create: `src/runtime/registry.ts`（覆写生成版）
- Create: `tests/runtime/registry.test.ts`

**Interfaces:**
- Consumes: Task 10、Task 11
- Produces:

```ts
// runtime/registry.ts
export const declared: Map<string, PageMeta>;      // 44
export const pages: Map<string, PageMeta>;         // 按 active 过滤
export const componentRegistry: Record<string, ComponentType>;
export const componentPreloaders: Record<string, () => Promise<void>>;
export function buildPages(
  discovered: Record<string, { default: PageMeta }>,
  active: readonly string[],
): { declared: Map<string, PageMeta>; pages: Map<string, PageMeta> };
```

- [ ] **Step 1: 写 `buildPages` 纯函数 + 模块装配**

```ts
export function buildPages(discovered, active) {
  const declared = new Map<string, PageMeta>();
  for (const mod of Object.values(discovered)) {
    const meta = mod.default;
    if (declared.has(meta.key)) throw new Error(`duplicate page key: ${meta.key}`);
    declared.set(meta.key, meta);
  }
  const activeSet = new Set(active);
  return { declared, pages: new Map([...declared].filter(([k]) => activeSet.has(k))) };
}

const discovered = import.meta.glob("../modules/**/meta.ts", { eager: true }) as
  Record<string, { default: PageMeta }>;
export const { declared, pages } = buildPages(discovered, ACTIVE_COMPONENT_KEYS);
const lazy = new Map(
  [...pages].map(([k, m]) => [k, createLazyPage(() => m.load().then((r) => r.default))]),
);
export const componentRegistry = Object.fromEntries([...lazy].map(([k, p]) => [k, p.Component]));
export const componentPreloaders = Object.fromEntries([...lazy].map(([k, p]) => [k, p.preload]));
```

`createLazyPage` 的 loader 签名是 `() => Promise<ComponentType>`（`runtime/lazy-page.ts:31`），**不是** module，所以必须 `.then((r) => r.default)`。

- [ ] **Step 2: 写 registry 测试**

```ts
expect(declared.size).toBe(44);                       // Review Focus #4
expect(pages.size).toBe(40);                          // 当前 schema 激活数
const inactive = ACTIVE_COMPONENT_KEYS.includes("biz.mall") ? null : "biz.mall";
if (inactive) expect(componentRegistry[inactive]).toBeUndefined();   // Focus #2，动态
expect(componentRegistry["system.users"]).toBeTypeOf("function");
expect(componentPreloaders["system.users"]).toBeTypeOf("function");
expect(() => buildPages({ a: { default: dup }, b: { default: dup } }, ["x"]))
  .toThrow(/duplicate page key/);                     // Focus #3
// Focus #6：不渲染任何 Provider 即可断言（模块级）
expect(pages.size).toBeGreaterThan(0);
```

Focus #5（重试）复制 `tests/shell/lazy-page.test.tsx` 的失败重试用例，被测对象换成 `componentRegistry["system.users"]`，断言 `retryComponent` 后再次加载成功。

- [ ] **Step 3: 验证**

```bash
pnpm --filter forge-admin-web exec tsc --noEmit
pnpm --filter forge-admin-web exec vitest run
```

- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/runtime/registry.ts apps/forge-admin/web/tests/runtime/registry.test.ts
git commit -m "refactor(web): derive registry from meta modules filtered by active keys"
```

### Task 13: 骨架表退场 + 门禁改读 meta

**Files:**
- Modify: `src/runtime/page-archetypes.ts`（删表，改为读 `pages`）
- Modify: `tests/shell/page-archetypes.test.ts`
- Modify: `scripts/check-admin-frontends.mjs`（改读 `src/modules/**/meta.ts`，删 `PAGE_ALLOWLIST` / `FEATURE_GATED_KEYS`）
- Modify: `scripts/check-standards.ps1:168-179`（registry 内容断言改为读 `meta.ts` 集合）

**Interfaces:**
- Consumes: Task 12
- Produces: `pageArchetype(key)` 读 `pages`；门禁由"抠 registry 文本"改为"扫 meta.ts"

- [ ] **Step 1: 删表，改 `pageArchetype`**

```ts
import { pages } from "./registry";
import type { PageArchetype } from "@/core/page-meta";
export function pageArchetype(key: string): PageArchetype {
  return pages.get(key)?.archetype ?? "table";
}
```

- [ ] **Step 2: 改 `page-archetypes.test.ts`**

**保留原测试的 5 条具体断言**（`dashboard`→`dashboard`、`ops.assistant`→`chat`、`ops.kb`→`table`、`profile`→`form`、`system.infra.mail`→`settings`），只把 `unknown.page` 改走"表里没有则 `table`"。

- [ ] **Step 3: 改门禁**

遍历 `src/modules/**/meta.ts` 取 `key` 得 `keySet`；断言无重复、`menuKeys ⊆ keySet`、`ACTIVE_COMPONENT_KEYS ⊆ keySet`；删除 `PAGE_ALLOWLIST`、`FEATURE_GATED_KEYS`；新增断言 `src/registry.tsx` 与 `src/modules/*/page.tsx` 之外无孤儿。

- [ ] **Step 4: 验证**（六项门槛）
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/runtime apps/forge-admin/web/tests scripts/check-admin-frontends.mjs scripts/check-standards.ps1
git commit -m "refactor(web): retire archetype table and read component keys from meta modules"
```

### Task 14–19: 按域搬家

六次提交。每个任务重复同一组步骤，只是范围不同。

| 任务 | 域 | 迁入真实实现 |
|---|---|---|
| 14 | system | `pages/{users,roles,menus,depts,dicts,params}.tsx`、`pages/menus/*` |
| 15 | monitor | `pages/{sessions,login-logs,audit,server-monitor}.tsx` |
| 16 | ops | `pages/{jobs,files,runs,assistant,kb,mcp,messaging}.tsx` + `admin/modules/{messaging,assistant,kb,mcp,runs}` |
| 17 | infra | `pages/{ai,integrations,payment}.tsx` + `admin/modules/{ai,integrations,payment,storage}` |
| 18 | biz | `pages/{orders,crm,mall,distribution,affiliate}.tsx` + `admin/modules/{mall,distribution,affiliate}` |
| 19 | member + 顶层 | `pages/{members,dashboard,profile,dashboard-view}.tsx` |

**Files（每个域任务）:**
- Modify: `src/modules/<域>/**/page.tsx`（改为真实实现）
- Delete: 该域的 `src/pages/*`、`src/admin/modules/*`
- Modify: 该域测试的路径引用

**Interfaces:**
- Consumes: Task 13
- Produces: `modules/<域>/<页>/page.tsx` 默认导出 `ComponentType`

- [ ] **Step 1: 把 `page.tsx` 的再导出壳替换为真实实现**（内容移入同目录 `page.tsx`；若原页面有同域私有子组件，一并移入 `parts/`）
- [ ] **Step 2: 删旧文件**
- [ ] **Step 3: 同步该域测试路径**（注意总量：`admin/modules` 46 处 + `src/pages` 14 处，跨 26 个测试文件，不只 3 个 matrix 测试）
- [ ] **Step 4: 验证**（tsc + vitest + check-admin-frontends）
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/modules apps/forge-admin/web/src/pages apps/forge-admin/web/src/admin apps/forge-admin/web/tests
git commit -m "refactor(web): move <域> pages into modules/<域>"
```

### Task 20: 删除旧目录 + 门禁收口

**Files:**
- Delete: `src/pages/`、`src/admin/`、`src/shell/`
- Modify: `scripts/check-standards.ps1:182-184`（`src/admin` 条目）、`:217`（`src/pages` 扫描）
- Modify: `scripts/check-frontend-isolation.ps1:24`（`src/admin/index.ts`）
- Modify: `apps/forge-admin/web/scripts/check-query-boundaries.mjs`（`filesUnder("pages")` 与 `filesUnder("admin","modules")` 改扫 `src/modules`）
- Create: 无

**Interfaces:**
- Consumes: Task 19
- Produces: 四个旧目录不存在；三个门禁脚本不再引用它们，`check:query-boundaries` 继续对 `src/modules` 生效

- [ ] **Step 1: 确认无引用**

```bash
git grep -n -E '(@/)?(pages|admin|shell)/' -- 'apps/forge-admin/web/src/**/*.ts' 'apps/forge-admin/web/src/**/*.tsx'
```

Expected: 无命中（用 `git grep` 而不是 `Select-String`，避免命中注释与文档）。

- [ ] **Step 2: 删除 + 改三个门禁脚本 + 验证**

```bash
pnpm --filter forge-admin-web run check:query-boundaries
```

Expected: `QUERY BOUNDARIES OK.`。先改扫描根再跑——若脚本仍指向已删目录，它会对空集合"静默通过"，这次运行必须是改完之后。
- [ ] **Step 3: 端到端（人工）**

```bash
cd apps/forge-admin/web && node scripts/ui-golden-path.mjs && node scripts/ui-check.mjs
```

需要 dev-admin-stack。若无法起栈，在提交信息里记"e2e 未验证"。

- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src apps/forge-admin/web/DESIGN.md scripts/check-standards.ps1 scripts/check-frontend-isolation.ps1
git commit -m "refactor(web): remove legacy pages, admin and shell directories"
```

### Checkpoint: after Tasks 10–20

- [ ] 六项门槛全绿
- [ ] `src/modules/**/meta.ts` 恰好 44 个
- [ ] 端到端已跑或显式记为未验证
- [ ] 人工确认：多页签开合、预取、骨架屏正常

---

# S4 移除 Refine

### Task 21: 先写守卫对照测试

**Files:**
- Create: `tests/app/auth-guard.test.tsx`

**Interfaces:**
- Consumes: Task 20
- Produces: 锁定当前行为的测试，Task 22 用它验证无回归

- [ ] **Step 1: 写测试**（未登录 → `/login`；已登录访问 `/login` → `/dashboard`；`/auth/me` 401 不渲染内容）
- [ ] **Step 2: 在当前实现（仍含 Refine）下跑通**

```bash
pnpm --filter forge-admin-web exec vitest run tests/app/auth-guard.test.tsx
```

- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/tests/app/auth-guard.test.tsx
git commit -m "test(web): pin current auth guard behavior before removing refine"
```

### Task 22: 自建 auth + 401 接线

**Files:**
- Create: `src/app/auth/{auth-provider.tsx,require-auth.tsx,session-loss.ts}`
- Create: `src/app/{document-title.ts,before-leave.ts}`
- Modify: `src/app/App.tsx`（去 `Refine`/`Authenticated`/`useNotificationProvider`/`DocumentTitleHandler`/`UnsavedChangesNotifier`）
- Modify: `src/core/auth/identity.ts`
- Modify: `src/app/routes/login`（`useLogin`）、`layout/{CommandPalette,HeaderActions}.tsx`、`modules/profile`（`useLogout`）
- Modify: **8 个测试 mock**：`tests/pages/{files-upload,integrations-config,members,messaging-campaigns,storage-config,verification-policy}.test.tsx`、`tests/a11y/controls.test.tsx`、`tests/admin/identity-query.test.tsx`
- Create: `tests/app/session-loss.test.tsx`

**Interfaces:**
- Consumes: `@/core/http/client`、`@/core/auth/session-hint`、`@/runtime/query-cache`
- Produces:

```ts
export function AuthProvider(props: { children: ReactNode }): JSX.Element;
export function useAuth(): { identity: Identity | null; login(v: LoginVars): Promise<void>; logout(): Promise<void>; refetch(): void };
export function RequireAuth(props: { children: ReactNode }): JSX.Element;
export function handleUnauthorized(): void;
```

- [ ] **Step 1: `session-loss.ts`**

```ts
export function createSessionLoss(deps: { client; queryClient; navigate; clearSessionHint; clearQueryCache }) {
  return function handleUnauthorized() {
    deps.clearSessionHint();
    deps.clearQueryCache();
    deps.queryClient.clear();
    deps.client.resetUnauthorizedLatch();
    deps.navigate("/login", { replace: true });
  };
}
```

依赖注入而非模块级 import，避免 `app` 反向被抓取。

- [ ] **Step 2: `AuthProvider` 挂载/卸载 `client.setUnauthorizedHandler`**
- [ ] **Step 3: 补全副作用**——登录成功：`markSessionHint()` + `syncLocale()` + 跳 `/dashboard`；登出：`clearSessionHint()` + `clearQueryCache()`；`check()` 失败：两者 + `authApi.invalidateMe()`
- [ ] **Step 4: `identity-query.test.tsx` 的 `Refine` 包裹改为 `AuthProvider` 包裹**
- [ ] **Step 5: 写 401 测试**（一次 401 → 清缓存 + 跳登录；第二次 401 不重复跳，latch 生效）
- [ ] **Step 6: 验证**（`auth-guard` + `session-loss` + 全量）
- [ ] **Step 7: Commit**

```bash
git add apps/forge-admin/web/src/app apps/forge-admin/web/src/layout apps/forge-admin/web/src/modules apps/forge-admin/web/tests
git commit -m "feat(web): replace refine guards with app-owned auth and wire the 401 handler"
```

### Task 23: 删除 Refine 依赖

**Files:**
- Modify: `apps/forge-admin/web/package.json`（移除 3 个 `@refinedev/*`）
- Delete: `src/i18n/refine.ts`
- Modify: `.dependency-cruiser.cjs`（加 `no-refinedev`）

**Interfaces:**
- Consumes: Task 22
- Produces: `@refinedev` 0 引用

- [ ] **Step 1: 卸依赖**

```bash
pnpm --filter forge-admin-web remove @refinedev/core @refinedev/antd @refinedev/react-router
```

- [ ] **Step 2: 验证**（六项门槛）
- [ ] **Step 3: 端到端（人工）**：同 Task 20 Step 3
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/package.json pnpm-lock.yaml apps/forge-admin/web/src/i18n apps/forge-admin/web/.dependency-cruiser.cjs
git commit -m "refactor(web): drop refine dependencies"
```

---

### Checkpoint: after Tasks 21–23

- [ ] 六项门槛全绿
- [ ] `@refinedev` 0 引用；`src/i18n/refine.ts` 已删除
- [ ] 端到端已跑或显式记为未验证
- [ ] 人工确认：登录、登出、会话过期回跳、未登录深链跳转四条路径均正常

---

# S5 CRUD 引擎

### Task 24: `core/crud` 列表层

**Files:**
- Create: `src/core/crud/{use-crud-list.ts,columns.ts,table.tsx}`
- Delete: `src/pages/crud/use-crud-list.ts`（旧签名为 `useCrudList({resourceId, input, load})`）
- Modify: `src/pages/crud-page.tsx`（改调新 hook）
- Modify: `tests/pages/use-crud-list.test.tsx`（旧签名测试改写）
- Create: `tests/core/crud/use-crud-list.test.ts`

**Interfaces:**
- Consumes: `@/core/query/*`、`@/core/resources/*`
- Produces:

```ts
export function useCrudList(resource: CrudResource, input: ResourceListInput): {
  rows: Row[]; total: number; loading: boolean;
  page: number; setPage(n: number): void;
  filters: ListFilterValues; setFilters(v: ListFilterValues): void;
  selection: string[]; setSelection(ids: string[]): void;
  refetch(): void;
};
```

> 新旧同名不同签名，属**有意的替换**：旧 hook 是 `crud-page` 的内部管道，随拆分一起淘汰。`tests/pages/use-crud-list.test.tsx` 必须同步改写，否则 tsc 与测试双红。

- [ ] **Step 1: 写新测试**（查询、分页、筛选、选中）
- [ ] **Step 2: 跑测试确认失败**
- [ ] **Step 3: 实现 hook**
- [ ] **Step 4: 跑测试确认通过**
- [ ] **Step 5: 改 `crud-page.tsx` 消费新 hook，跑 `tests/pages`**
- [ ] **Step 6: Commit**

```bash
git add apps/forge-admin/web/src/core/crud apps/forge-admin/web/src/pages apps/forge-admin/web/tests
git commit -m "refactor(web): replace crud list plumbing with a resource-scoped hook"
```

### Task 25: `core/crud/fields` 抽取

**Files:**
- Create: `src/core/crud/fields/{text,number,select,async-select,switch,permission-code,permission-codes,menu-tree,relation}.tsx`
- Delete: `pages/crud-page.tsx` 中对应实现
- Create: `tests/core/crud/fields.test.tsx`

- [ ] **Step 1–4:** 逐组件 TDD（可合并一次提交）
- [ ] **Step 5: 验证**（tsc + `tests/core` + `tests/pages`）
- [ ] **Step 6: Commit**

```bash
git add apps/forge-admin/web/src/core/crud apps/forge-admin/web/src/pages apps/forge-admin/web/tests/core
git commit -m "refactor(web): split crud editor fields into focused components"
```

### Task 26: toolbar / drawer / detail

**Files:**
- Create: `src/core/crud/{toolbar,drawer,detail}.tsx`
- Move: `src/pages/crud/toolbar-actions.ts` → `src/core/crud/toolbar-actions.ts`
- Move: `src/pages/crud/use-permission-codes.ts` → `src/core/crud/use-permission-codes.ts`
- Modify: `src/pages/crud-page.tsx`（收敛为 `<CrudPageLayout>` 薄编排）

- [ ] **Step 1: 搬迁三个区块**
- [ ] **Step 2: 验证**（tsc + vitest）
- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/src/core/crud apps/forge-admin/web/src/pages
git commit -m "refactor(web): split crud toolbar, drawer and detail out of the page"
```

### Task 27: 14 个页面改为自行组装

**Files:**
- Modify: `modules/system/{users,roles,depts,dicts,params}/page.tsx`、`modules/biz/orders/page.tsx`、`modules/biz/crm/*/page.tsx`（5）、`modules/biz/{mall,distribution,affiliate}/page.tsx`
- Modify: 对应 `tests/pages/*`

- [ ] **Step 1: 逐页迁移**（每 3 页一次提交）
- [ ] **Step 2: 验证**（tsc + vitest 全量）
- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/src/modules apps/forge-admin/web/tests
git commit -m "refactor(web): compose resource pages from crud primitives"
```

---

# S6 i18n

### Task 28: 语言包物理拆分

**Files:**
- Create: `src/core/i18n/locales/{en,zh}/{common,system,monitor,ops,infra,biz,ai}.ts`
- Create: `src/core/i18n/locales/index.ts`（合并为单 namespace）
- Delete: `src/core/platform/i18n/{en-US,zh-CN}.ts`
- Modify: `scripts/check-admin-frontends.mjs:187-188`（`I18N_EN`/`I18N_ZH` 指向新路径，或改为目录扫描）
- Modify: `scripts/check-standards.ps1:217`（`src/admin/shell/i18n` 扫描路径）

- [ ] **Step 1: 按顶层键切分，`locales/index.ts` 展开合并，`resources` 保持 `{ <locale>: { translation: {...} } }`**
- [ ] **Step 2: 同步两个门禁脚本的硬编码路径**
- [ ] **Step 3: 验证**

```bash
pnpm --filter forge-admin-web exec vitest run tests/admin/i18n-coverage.test.ts
node scripts/check-admin-frontends.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-standards.ps1
```

Expected: 逐键深查仍成立；门禁 OK。

- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/core/i18n scripts/check-admin-frontends.mjs scripts/check-standards.ps1
git commit -m "refactor(web): split locale dictionaries by domain without changing key paths"
```

### Task 29: 门禁 i18n 比对改造

**Files:**
- Modify: `scripts/check-admin-frontends.mjs:593-605`

- [ ] **Step 1: 改为"合并 7 个模块后对拍"，判定规则不变**
- [ ] **Step 2: 验证**（人为删一个键应报错）
- [ ] **Step 3: Commit**

```bash
git add scripts/check-admin-frontends.mjs
git commit -m "chore(web): compare i18n parity after merging split locale modules"
```

---

# S7 收口

### Task 30: 门禁转 error + 文档收口

**Files:**
- Modify: `apps/forge-admin/web/.dependency-cruiser.cjs`（`warn` → `error`）
- Modify: `docs/STANDARDS.md`（`:46` `:140` `:169-174` `:183` `:225`）
- Modify: `AGENTS.md:25` 与前端条目
- Modify: `docs/FRONTENDS.md`（`:53-61` `:73`）
- Modify: `apps/forge-admin/web/DESIGN.md`（§Directory）
- Modify: `scripts/check-admin-frontends.mjs`（删被 dep-cruiser 覆盖的规则）

> `docs/STANDARDS.md` 自述优先级最高（`:7`），且 `:169` 明确"不新增顶层 `src/modules` 层"、`:171` "`registry.tsx` 路径不变"、`:172` 引用 `src/admin/shell/i18n`、`:174` 引用 `src/shell/manifest.ts`。本次重构**有意推翻这四条**，必须同一提交内改文，否则规范在说谎。

- [ ] **Step 1: 转 error 并跑**

```bash
pnpm --filter forge-admin-web exec depcruise src --config .dependency-cruiser.cjs
```

Expected: 0 error。存量违规逐条修复。

- [ ] **Step 2: 反向验证门禁有效**

在 `modules/system/users/page.tsx` 临时加 `import "@/runtime/registry"`，跑 depcruise。

Expected: `modules-no-app-layout` 或相关规则报 error。确认后删除该行。

- [ ] **Step 3: 文档同步**（按上面 Files 逐处改）
- [ ] **Step 4: 最终验收**

```bash
pnpm --filter forge-admin-web exec tsc --noEmit
pnpm --filter forge-admin-web exec vitest run
pnpm --filter forge-admin-web exec depcruise src --config .dependency-cruiser.cjs
node scripts/check-admin-frontends.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-frontend-isolation.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-standards.ps1
```

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/.dependency-cruiser.cjs AGENTS.md docs/STANDARDS.md docs/FRONTENDS.md apps/forge-admin/web/DESIGN.md scripts/check-admin-frontends.mjs
git commit -m "chore(web): enforce layer rules and update frontend architecture docs"
```

### Checkpoint: after Tasks 24–30

- [ ] 六项门槛全绿，dep-cruiser 0 error
- [ ] 反向验证已执行（故意违规能被拦下）
- [ ] 端到端已跑或显式记为未验证
- [ ] 人工确认：44 个页面可访问，无空白页

---

# S8 加载性能、缓存与重渲染

## 实测基线（2026-12-10，`pnpm --filter forge-admin-web build` 实测）

| 指标 | 实测值 |
|---|---|
| JS 总量 | 5,723,931 字节 / 57 个 chunk |
| CSS 总量 | 122,555 字节 / 1 个文件 |
| 构建耗时 | 1 分 51 秒 |
| `index-*.js`（主包） | 2,286,608 字节，gzip 698.64 kB |
| `ri-*.js`（Remix 图标全集） | 1,041,519 字节，gzip 256.62 kB |
| `lucide-*.js`（Lucide 图标全集） | 726,603 字节，gzip 108.90 kB |
| `Table-*.js`（pro-components） | 587,413 字节，gzip 182.44 kB |
| `CartesianChart-*.js`（recharts） | 407,761 字节，gzip 118.03 kB |
| `Table-*.js`（antd） | 192,903 字节，gzip 60.58 kB |

**首屏估算 ≈ 1.18 MB gzip**（主包 699 + 图标 366 + 首页 dashboard 的 recharts 118）。

**最大单项**：`components/icon.tsx:33-41` 的 `MenuIcon` 每次挂载都调 `ensureIconCollections(["ri","lucide"])`，而 `icon-collections.ts:17-18` 是整包 `import("@iconify-json/ri")`。侧边栏每个菜单项都渲染 `MenuIcon`，于是**为了显示约 40 个图标，下载 1.77 MB（gzip 366 kB）的两套完整图标库**。

## 排序（相对主计划的位置）

- **P1** 在 **Task 1 之前**（否则没有基线可比）
- **P2–P4** 在 **Task 1 之后、Task 2 之前**——此时文件还在原位，改动面最小；后续 Task 8/23 搬这些文件时改动随文件走
- **P5–P9** 在 **Task 30 之后**
- **P10** 并入 **Task 30** 的最终验收

## 已经做对、不要"顺手改"的三处

1. `src/admin/query/policies.ts` 的 `reference`(5min)/`page`(30s)/`live`(无 staleTime) 分层，配 `src/shell/query-client.ts` 的 `refetchOnMount: false` 与 keep-alive 语义——刻意的设计。
2. `src/shell/use-polling.ts:15-19` + `src/shell/use-page-visible.ts:19-23` + `src/pages/server-monitor.tsx:60-69`：隐藏 tab 会 `clearInterval`，重新可见补一次 reload。全仓唯一轮询点，**没有跨 tab 叠加**。
3. `src/pages/crud-page.tsx:967-1099` 的列定义 `useMemo`、`:765-798`/`:859-861` 的 `useCallback`、`src/tab-context.tsx:325-352` 的 context value `useMemo`。

---

### Task P1: 构建基线快照

**Files:**
- Create: `apps/forge-admin/web/scripts/bundle-report.mjs`
- Modify: `apps/forge-admin/web/package.json`（`perf:report`）
- Create: `docs/superpowers/baselines/2026-12-10-frontend-bundle-baseline.json`

**Interfaces:**
- Consumes: 无
- Produces: `pnpm --pm-on-fail=ignore --filter forge-admin-web run perf:report` 输出每 chunk 字节数与总量；`perf:report --write` 写回基线 JSON

- [ ] **Step 1: 写脚本**（读 `dist/**/*.js,*.css`，按大小排序输出，支持 `--write` 落基线）
- [ ] **Step 2: 构建并记录**

```bash
pnpm --pm-on-fail=ignore --filter forge-admin-web build
pnpm --pm-on-fail=ignore --filter forge-admin-web run perf:report -- --write
```

- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/scripts/bundle-report.mjs apps/forge-admin/web/package.json docs/superpowers/baselines/2026-12-10-frontend-bundle-baseline.json
git commit -m "chore(web): record bundle baseline and per-chunk report"
```

### Task P2: 关闭窗口聚焦/重连触发的批量重取

**Files:**
- Modify: `apps/forge-admin/web/src/shell/query-client.ts`
- Create: `apps/forge-admin/web/tests/shell/query-client.test.ts`

**Interfaces:**
- Consumes: 无
- Produces: `ADMIN_QUERY_CLIENT_CONFIG.defaultOptions.queries` 含 `refetchOnWindowFocus: false`、`refetchOnReconnect: false`

- [ ] **Step 1: 写测试**

断言 `ADMIN_QUERY_CLIENT_CONFIG.defaultOptions.queries` 的 `refetchOnWindowFocus === false`、`refetchOnReconnect === false`、`refetchOnMount === false`、`gcTime` 为有限数（P3 后）。

- [ ] **Step 2: 跑测试确认失败**
- [ ] **Step 3: 补两行默认值**

```ts
queries: {
  refetchOnMount: false,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
  gcTime: Infinity, // P3 改成有限值
},
```

理由写进注释：keep-alive 下每个已访问 tab 的 observer 仍存活，`refetchOnMount: false` 挡不住 focus 重取（`shouldFetchOn` 只看 field，与挂载无关），一次 Alt-Tab 会让 8–20 个 query 同时重发。

- [ ] **Step 4: 跑测试确认通过 + 全量**
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/shell/query-client.ts apps/forge-admin/web/tests/shell/query-client.test.ts
git commit -m "perf(web): stop refetching every tab on window focus and reconnect"
```

### Task P3: `gcTime` 有限化 + 分页 key 主动回收

**Files:**
- Modify: `apps/forge-admin/web/src/shell/query-client.ts`
- Modify: `apps/forge-admin/web/src/admin/query/policies.ts:7-15`
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx`（翻页时回收同 resource 的旧分页 key）
- Create: `apps/forge-admin/web/tests/shell/query-cache-bound.test.ts`

**Interfaces:**
- Consumes: Task P2
- Produces: `gcTime` 为有限值（`10 * 60_000`）；`pruneListPages(queryClient, resourceId, keepKey)` 删除同 resource 的旧分页条目

- [ ] **Step 1: 写测试**——连续翻 10 页后，`queryClient.getQueryCache().findAll({ queryKey: resourceListPrefix })` 的条目数 ≤ 2
- [ ] **Step 2: 实现 `pruneListPages` 并在翻页处调用**
- [ ] **Step 3: `gcTime` 从 `Infinity` 改为 `10 * 60_000`**，`policies.ts` 两处同步
- [ ] **Step 4: 验证**（tsc + vitest）
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/shell/query-client.ts apps/forge-admin/web/src/admin/query/policies.ts apps/forge-admin/web/src/pages/crud-page.tsx apps/forge-admin/web/tests/shell/query-cache-bound.test.ts
git commit -m "perf(web): bound query cache growth across pagination"
```

### Task P4: 图标子集（最大单项）

**Files:**
- Create: `apps/forge-admin/web/scripts/generate-icon-subset.mjs`
- Create: `apps/forge-admin/web/src/components/icon-subset.generated.ts`
- Modify: `apps/forge-admin/web/src/components/icon.tsx`
- Modify: `apps/forge-admin/web/src/components/icon-collections.ts`
- Modify: `apps/forge-admin/web/src/components/icon-picker.tsx`

**Interfaces:**
- Consumes: 无
- Produces: `ICON_SUBSET: Record<string, string>`（icon id → SVG body）；`MenuIcon` 命中子集时不加载完整包

**已知事实**：`crates/modules/**/*.rs` 里有 **52 处** `icon: Some("ri:…")` 字面量，覆盖全部默认菜单图标；`ri` 完整包 1.04 MB、`lucide` 727 kB。

- [ ] **Step 1: 写生成脚本**——扫 `crates/modules/**/*.rs` 的 `icon: Some("(ri|lucide):…")` 与前端 `FALLBACK_BY_PREFIX`，从 `@iconify-json/ri` / `lucide` 的 JSON 中裁出这几十个图标，生成 `icon-subset.generated.ts`
- [ ] **Step 2: 改 `MenuIcon`**——命中子集直接渲染 `<svg>`（或 `Icon` + `addIcon`），**不调** `ensureIconCollections`
- [ ] **Step 3: 子集未命中时回退**——（运维自定义图标）动态 import 对应完整包并 `addCollection`，保持现状行为，只是默认路径不再付这个代价
- [ ] **Step 4: `icon-picker` 仍按需加载完整包**（它本来就是独立 chunk，且只在打开时渲染）
- [ ] **Step 5: 写测试**——`MenuIcon` 渲染 `ri:dashboard-line` 时断言未触发完整包加载（对 `ensureIconCollections` 打 spy）；子集覆盖 Rust 种子的全部 52 个 id
- [ ] **Step 6: 重新构建，记录 chunk 变化**

```bash
pnpm --pm-on-fail=ignore --filter forge-admin-web build
pnpm --pm-on-fail=ignore --filter forge-admin-web run perf:report
```

Expected: `ri`/`lucide` 不再出现在**首加载**路径（只在 picker 打开时下载）；首屏 gzip 下降 ≥ 300 kB。

- [ ] **Step 7: Commit**

```bash
git add apps/forge-admin/web/scripts/generate-icon-subset.mjs apps/forge-admin/web/src/components apps/forge-admin/web/tests
git commit -m "perf(web): ship an icon subset for menus instead of both full collections"
```

### Task P5: keep-alive 运行时限流 + LRU

**Files:**
- Modify: `apps/forge-admin/web/src/app/tab-context.tsx`
- Modify: `apps/forge-admin/web/src/runtime/tab-visits.ts`
- Modify: `apps/forge-admin/web/src/layout/TabKeepAlive.tsx`

**Interfaces:**
- Consumes: Task 20
- Produces: `MAX_OPEN_TABS`（12）在 `openTab`/`setTabs` 处生效；`tab-visits` 由 `Set` 改为带序结构，暴露 `mostRecent(visited, active, k)`

**已知事实**：`MAX_RESTORED_TABS = 24`（`tab-context.tsx:64`）只用于**恢复**路径（`:70-73`、`:166`），运行时无上限；`keepAlive` 默认 `true`（`menu/runtime.ts:108`）；`TabKeepAlive.tsx:195` 只对 `keep_alive === false` 卸载。

- [ ] **Step 1: 写测试**——打开 15 个 tab，挂载的 pane ≤ 12，且被淘汰的是最久未激活且 `closable`
- [ ] **Step 2: 实现上限与驱逐**（超限时关闭最久未激活的可关闭 tab；`keepAlive:false` 的本来就不挂载）
- [ ] **Step 3: 验证**（tsc + vitest + 人工：开 15 个 tab 观察内存）
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/app/tab-context.tsx apps/forge-admin/web/src/runtime/tab-visits.ts apps/forge-admin/web/src/layout/TabKeepAlive.tsx apps/forge-admin/web/tests
git commit -m "perf(web): cap mounted keep-alive panes and evict the least recent"
```

### Task P6: 拆 `TabActivePathContext` + `AdminLayout` memo 化

**Files:**
- Modify: `apps/forge-admin/web/src/app/tab-context.tsx`
- Modify: `apps/forge-admin/web/src/layout/AdminLayout.tsx`
- Create: `apps/forge-admin/web/tests/layout/admin-layout-render.test.tsx`

**Interfaces:**
- Consumes: Task P5
- Produces: `TabActivePathContext`（只含 `active: string`）；`AdminLayout` 不再订阅含 `location.pathname` 的 context

**已知事实**：`tab-context.tsx:325-352` 的 value 依赖 `location.pathname`，`AdminLayout.tsx:105` 只解构 `{tabs, openTab}` 却仍因 context 引用变化整体重渲染；`AdminLayout.tsx:245-369` 有 8 个每次新建的内联对象/函数（`menuProps`、`token` 四层嵌套、`subMenuItemRender`、`menuItemRender`、`menuFooterRender`、`onMenuHeaderClick`、`contentStyle`、`collapsedButtonRender`）。

- [ ] **Step 1: 写测试**——用 `React.Profiler` 计数：在同一路由下切换 tab，`AdminLayout` 的重渲染次数应从 N 降到 ≤1
- [ ] **Step 2: 拆 context**——`active` 移到 `TabActivePathContext`，`MultiTabs`/`TabKeepAlive` 直接消费
- [ ] **Step 3: memo 化 8 个 props**（`useMemo` 依赖 `[selectedPath, classicSider, settings.primary, token.colorText, token.colorTextSecondary]`；`useCallback` 依赖 `[navByTarget, preload, narrowNav]`）
- [ ] **Step 4: 验证**（测试 + 人工：切 tab 时侧边栏不再闪）
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/app/tab-context.tsx apps/forge-admin/web/src/layout/AdminLayout.tsx apps/forge-admin/web/tests/layout/admin-layout-render.test.tsx
git commit -m "perf(web): isolate active path and memoize ProLayout props"
```

### Task P7: `deriveResources` 惰性求值 + checksum 拆分

**Files:**
- Modify: `apps/forge-admin/web/src/core/resources/resource-registry.ts`（原 `admin/shell/resources.ts`）
- Create: `apps/forge-admin/web/src/spec/checksum.ts`
- Modify: `apps/forge-admin/web/src/runtime/manifest.ts`
- Create: `apps/forge-admin/web/tests/core/resource-registry-lazy.test.ts`

**Interfaces:**
- Consumes: Task 20
- Produces: `getCrudResources()`（首次调用才 `deriveResources`，结果缓存）；`ADMIN_SCHEMA_CHECKSUM` 移入 `spec/checksum.ts`

**已知事实**：`admin/shell/resources.ts:2` 直接 `import adminSchema from "@/spec/admin-schema.json"`（234,677 字节），`:148` 在**模块顶层**调用 `deriveResources`；`manifest.ts:1` 只为拿一个 checksum 就拉了整个 `generated.ts`（26,676 字节）。

- [ ] **Step 1: 写测试**——import 该模块后 `deriveResources` 未被调用；首次 `getCrudResources()` 后调用 1 次；再次调用仍是 1 次
- [ ] **Step 2: 改惰性**，把 `crudResources` 等导出改为 `getCrudResources()`（同步 getter，内部 memo）
- [ ] **Step 3: 拆 checksum** 到 `spec/checksum.ts`，`manifest.ts` 改 import
- [ ] **Step 4: 重新构建对比**

```bash
pnpm --pm-on-fail=ignore --filter forge-admin-web build
pnpm --pm-on-fail=ignore --filter forge-admin-web run perf:report
```

Expected: 主 chunk 下降 ≥ 30 kB gzip。

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/core/resources apps/forge-admin/web/src/spec/checksum.ts apps/forge-admin/web/src/runtime/manifest.ts apps/forge-admin/web/tests/core
git commit -m "perf(web): derive resources lazily and split schema checksum out of the shell"
```

### Task P8: ProTable 收紧 + `onCell` 复用

**Files:**
- Modify: `apps/forge-admin/web/src/core/crud/table.tsx`（原 `pages/crud-page.tsx` 的表格段）
- Create: `apps/forge-admin/web/tests/core/crud/table.test.tsx`

**Interfaces:**
- Consumes: Task 26
- Produces: `pageSizeOptions: ["10", "20", "50"]`；`onCell` 复用列定义时已算好的 `title`

**已知事实**：默认 `pageSize` 20（`resources.ts:128`），`showSizeChanger` 允许 100（`crud-page.tsx:1482`）；`:978-979`/`:1007-1008` 的 `onCell` 每次 cell 渲染都重新调 `columnLabel(column, tr)`，而同一列名在 `:976` 已算过一次。

- [ ] **Step 1: 写测试**（`columnLabel` 的调用次数不随行数线性增长）
- [ ] **Step 2: 改 `onCell` 复用已算好的标签**
- [ ] **Step 3: 收紧 `pageSizeOptions`**，去掉 100
- [ ] **Step 4: 验证**（tsc + vitest + 人工：50 行表格滚动）
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/core/crud/table.tsx apps/forge-admin/web/tests/core/crud
git commit -m "perf(web): tighten table page sizes and avoid per-cell label lookups"
```

### Task P9: 关系下拉补 `staleTime` 与可配置上限

**Files:**
- Modify: `apps/forge-admin/web/src/core/crud/use-relation-labels.ts`（原 `crud-page.tsx:169-193`）
- Create: `apps/forge-admin/web/tests/core/crud/relation-labels.test.ts`

**Interfaces:**
- Consumes: Task 25
- Produces: `useRelationLabels(resource)` 的每个 query 带 `staleTime: queryPolicy.reference.staleTime`；`?_limit=` 默认 50，可由资源覆盖

**已知事实**：`crud-page.tsx:156` 硬编码 `?_limit=200`；`:190` `retry: false` 但**无 `staleTime`**，默认 0 ⇒ 每次挂载重取（首次必发）。一个 CRUD 页可能命中 2–4 个 asyncSelect 列。

- [ ] **Step 1: 写测试**（断言 query options 含 staleTime；limit 默认 50）
- [ ] **Step 2: 改实现**
- [ ] **Step 3: 验证** + Commit

```bash
git add apps/forge-admin/web/src/core/crud/use-relation-labels.ts apps/forge-admin/web/tests/core/crud
git commit -m "perf(web): cache relation option queries and shrink the default page"
```

### Task P10: 性能预算门禁

**Files:**
- Create: `apps/forge-admin/web/scripts/check-bundle-budget.mjs`
- Modify: `apps/forge-admin/web/package.json`（`check:bundle`）
- Modify: Task 30 的最终验收清单

**Interfaces:**
- Consumes: Task P1（基线）、P4、P7
- Produces: 超预算退 1

**预算**（相对基线，而非绝对值，避免锁死）：

| 项 | 预算 |
|---|---|
| 图标相关 chunk 合计 gzip | ≤ 60 kB（基线 366 kB） |
| 首次路由 gzip（`index` + 首屏路由 chunk） | ≤ 基线的 75%（基线约 1.18 MB） |
| 主 chunk `index-*.js` gzip | ≤ 基线的 90%（基线 699 kB） |
| 任一新 chunk | 不得比基线新增 > 100 kB gzip |

- [ ] **Step 1: 写脚本**（读 `dist` + 基线 JSON，逐项比对）
- [ ] **Step 2: 接入 CI 与 Task 30 验收**
- [ ] **Step 3: 反向验证**——临时把 `ensureIconCollections` 改回全量，`check:bundle` 必须失败
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/scripts/check-bundle-budget.mjs apps/forge-admin/web/package.json
git commit -m "chore(web): enforce bundle budget in CI"
```

---

# S9 交互响应与输入性能

> S8 管"数据与渲染的宏观成本"（包体、缓存、重渲染范围）；S9 管"一次交互内部的响应"（点击、输入、滚动、流式输出）。**执行时点：Task 30 之后**，路径按重构后位置写，括号内是当前路径。

## 全局前提（已核实）

在 `apps/forge-admin/web/src` 下 grep `debounce | useDeferredValue | startTransition | useTransition` —— **0 命中**。全应用没有任何一处在文本搜索、过滤、流式输出路径上做调度让步。这是 R4/R5 的共同根因，也是一条可以机械守住的门禁（见 R9）。

## 必须保留、不要"优化"掉的四件事

1. `src/pages/crud/use-crud-list.ts:33` 的 `placeholderData: keepPreviousData` —— 翻页不白屏。
2. `src/menu-context.tsx:103-106` 的 stale-while-revalidate（先读缓存再 `void reload()`）—— 启动不闪空。
3. `src/layout/TabKeepAlive.tsx:195-198` 的按需挂载 —— 恢复的 Tab 不预发请求。
4. `src/shell/prefetch.ts:11-29` 的 in-flight 去重 —— 悬停预热只发一次。

---

### Task R1: 交互性能基线

**Files:**
- Create: `apps/forge-admin/web/tests/perf/interaction-budget.test.tsx`
- Create: `docs/superpowers/baselines/2026-12-10-frontend-interaction-baseline.md`

**Interfaces:**
- Consumes: Task 30
- Produces: 一个可复跑的渲染计数基线（`React.Profiler` 的 `actualDuration` + commit 次数）

- [ ] **Step 1: 写基线测试**——四个场景各测一次渲染计数与 commit 时长：切换 tab、菜单搜索输入 10 字符、表格翻页、助手输入 1 字符（对话 200 条）
- [ ] **Step 2: 记录数值到基线文档**（作为后续任务的前后对比）
- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/tests/perf docs/superpowers/baselines/2026-12-10-frontend-interaction-baseline.md
git commit -m "test(web): record interaction render-count baseline"
```

### Task R2: 刷新/关闭 Tab 不再清空全局 Query 缓存

**Files:**
- Modify: `apps/forge-admin/web/src/app/tab-context.tsx`（现 `src/tab-context.tsx`）
- Modify: `apps/forge-admin/web/src/runtime/query-cache.ts`（现 `src/shell/query-cache.ts`）
- Create: `apps/forge-admin/web/tests/app/tab-cache-scope.test.tsx`

**Interfaces:**
- Consumes: Task R1
- Produces: `invalidateTabQueries(path)`——只失效该 Tab 路径对应的资源 key；`clearQueryCache()` 仅用于登出

**证据**：`tab-context.tsx:318`（`refreshTab` 首行）、`:229`（`closeTab`）、`:253`（`closeOthers`）、`:267`（`closeLeft`）、`:286`（`closeRight`）、`:302`（`closeAll`）全部调 `clearQueryCache()`；`shell/query-cache.ts:14-16` 是 `activeClient?.clear()`，即 **`QueryClient.clear()` 全量清空**。

后果：`TabKeepAlive` 让隐藏 Tab 仍挂载，缓存被清后它们全部转为 pending 并重取——用户看不见，但网络和主线程在付费。

- [ ] **Step 1: 写测试**——打开 3 个 Tab，记录请求数；刷新其中 1 个，断言请求数只 +1（现状会 +3~+5）
- [ ] **Step 2: `refreshTab` 改为 `invalidateQueries({ queryKey: tabQueryPrefix(path) })`**
- [ ] **Step 3: 五个 `close*` 全部删除清缓存调用**（关 Tab 不改变数据）
- [ ] **Step 4: 保留登出路径**（`forge-provider.ts` 里的三处 `clearQueryCache` 是对的，不动）
- [ ] **Step 5: 验证** + Commit

```bash
git add apps/forge-admin/web/src/app/tab-context.tsx apps/forge-admin/web/src/runtime/query-cache.ts apps/forge-admin/web/tests/app/tab-cache-scope.test.tsx
git commit -m "perf(web): scope cache invalidation to the affected tab"
```

### Task R3: 助手流式回复逐事件 flush

**Files:**
- Modify: `apps/forge-admin/web/src/modules/ops/assistant/AssistantPage.tsx`（现 `src/admin/modules/assistant/AssistantPage.tsx`）
- Modify: `apps/forge-admin/web/src/modules/ops/assistant/eventStream.ts`
- Create: `apps/forge-admin/web/tests/modules/assistant-streaming.test.ts`

**Interfaces:**
- Consumes: Task R1
- Produces: `followAssistantEvents({ ..., onEvent })`——每收到一个事件即回调，不再等整条流结束

**证据**：`AssistantPage.tsx:114-120` `await followAssistantEvents(...)` 之后才进入 `:122-130` 的同步 `for` 循环逐 delta `setDraftReply`；React 会把同一同步块内的多次 `setState` 合批，于是用户看到的是"等整个 run 结束后答案一次性蹦出"。

- [ ] **Step 1: 写测试**——mock 流发出 50 个 delta、间隔 20ms；断言 delta #1 到达后 150ms 内 `draftReply` 非空
- [ ] **Step 2: `followAssistantEvents` 改为回调式 `onEvent`**
- [ ] **Step 3: `setDraftReply((prev) => prev + chunk)`**
- [ ] **Step 4: 验证**（首字延迟 < 100ms）+ Commit

```bash
git add apps/forge-admin/web/src/modules/ops/assistant apps/forge-admin/web/tests/modules/assistant-streaming.test.ts
git commit -m "perf(web): stream assistant deltas as they arrive"
```

### Task R4: 菜单搜索调度让步 + 列定义 memo

**Files:**
- Modify: `apps/forge-admin/web/src/modules/system/menus/MenuTreeTable.tsx`（现 `src/pages/menus/MenuTreeTable.tsx`）
- Modify: `apps/forge-admin/web/src/modules/system/menus/menu-admin-model.ts`

**Interfaces:**
- Consumes: Task R1
- Produces: 搜索输入走 `useDeferredValue`；`columns` 经 `useMemo`；`depthById` 依赖原始树而非过滤结果

**证据**：`MenuTreeTable.tsx:131` 受控 `onChange` 无防抖 → `:138` 每键重建整棵树（`menu-admin-model.ts:416-437` 对每个节点浅拷贝）→ `:157-160` 每键 `setExpandedKeys` → `:142-152` 每键重算深度 → `:211-353` 的 `columns` 是**裸数组字面量**，每次渲染重建 6 个 render 闭包 → `:417-423` `pagination={false}` 全量行渲染。一次击键 ≈ 2 次全表 reconciliation。

- [ ] **Step 1: 写测试**——300 个菜单节点，输入 10 字符，断言 `filterMenuTree` 调用 ≤ 2
- [ ] **Step 2: `query` 走 `useDeferredValue`**
- [ ] **Step 3: `columns` 包 `useMemo`；`depthById` 依赖 `fullTree`**
- [ ] **Step 4: `expandKeys` 比较改为 id 字符串比较，避免对象引用抖动**
- [ ] **Step 5: 验证** + Commit

```bash
git add apps/forge-admin/web/src/modules/system/menus apps/forge-admin/web/tests
git commit -m "perf(web): defer menu search and memoize tree columns"
```

### Task R5: 权限树搜索调度 + Map 复用

**Files:**
- Modify: `apps/forge-admin/web/src/core/crud/fields/permission-codes.tsx`（现 `src/pages/crud-page.tsx:352-436`）

**证据**：`:397-401` 搜索框无防抖；`:364-384` 每键全量扫描 + `new Map(rows.map(...))` + 逐节点回溯祖先链；`:386-389` 每键 `buildRoleTree`；`:424-436` `defaultExpandAll` 让树每次重挂。

- [ ] **Step 1: 写测试**——300 节点、输入 10 字符，`filtered` 计算总耗时 < 20ms 且每键至多一次 commit
- [ ] **Step 2: `useDeferredValue(keyword)`；`byId` Map 提到 `useMemo([rows])`**
- [ ] **Step 3: `Tree` 改受控 `expandedKeys`，去掉 `defaultExpandAll`**
- [ ] **Step 4: 验证** + Commit

```bash
git add apps/forge-admin/web/src/core/crud/fields/permission-codes.tsx apps/forge-admin/web/tests
git commit -m "perf(web): defer permission-tree search and reuse the node index"
```

### Task R6: 助手输入框拆分 + 滚动节流

**Files:**
- Modify: `apps/forge-admin/web/src/modules/ops/assistant/AssistantPage.tsx`

**证据**：`:309-311` 的 `input` state 挂在 `AssistantPage` 上，每次击键整页重渲，`:283` 的 `bubbles.map` 全量 reconciliation；`:71-73` 的 `scrollIntoView({behavior:"smooth"})` 依赖 `[bubbles, busy, draftReply]`，流式期间每个 delta 一次平滑滚动，与用户手动上翻冲突。

- [ ] **Step 1: 写测试**——`bubbles.length = 200` 时输入 1 字符，断言气泡列表不重渲
- [ ] **Step 2: 抽出 `<Composer onSend>`，自持输入 state**
- [ ] **Step 3: 气泡列表 `memo` 化**
- [ ] **Step 4: 滚动改为 `requestAnimationFrame` 节流的 `scrollTop = scrollHeight`，去掉 `behavior:"smooth"`**
- [ ] **Step 5: 验证** + Commit

```bash
git add apps/forge-admin/web/src/modules/ops/assistant
git commit -m "perf(web): isolate the composer and throttle transcript scrolling"
```

### Task R7: 表格单元格对象与闭包稳定化

**Files:**
- Modify: `apps/forge-admin/web/src/core/crud/table.tsx`（现 `src/pages/crud-page.tsx` 表格段）
- Modify: `apps/forge-admin/web/src/core/crud/columns.ts`

**证据**：`crud-page.tsx:978-979` 的 `onCell: () => ({ "data-label": ... })` 每次调用返回新对象；`:1001` 的 `render` 闭包每次渲染新建；`:1004-1081` 操作列每行 3–5 个 `Button`；`:1469` 只有 `scroll.x`，全仓 `virtual` 0 命中。

规模：100 行 × 20 列 = 2000 次 `render` + 2000 个 `onCell` 新对象，**每轮 Table 渲染**重来。

- [ ] **Step 1: 写测试**——100×20，断言 `onCell` 返回的对象按列复用同一引用，`renderCell` 调用次数 ≤ 2000
- [ ] **Step 2: `data-label` 提为列定义里的常量对象**
- [ ] **Step 3: 每列一个稳定的 `render`（按 `column.key` 缓存）**
- [ ] **Step 4: `editorOptions` 的数组预索引成 `Map`，消除 `renderCell` 里的 `.find()`**
- [ ] **Step 5: `pageSizeOptions` 收紧到 10/20/50**（与 P8 联动）
- [ ] **Step 6: 验证** + Commit

```bash
git add apps/forge-admin/web/src/core/crud apps/forge-admin/web/tests
git commit -m "perf(web): stabilize table cell objects and render closures"
```

### Task R8: 关系下拉引用稳定化 + 批量取 label

**Files:**
- Modify: `apps/forge-admin/web/src/core/crud/use-relation-labels.ts`
- Modify: `apps/forge-admin/web/src/core/crud/columns.ts`

**证据**：`crud-page.tsx:194-208` 的 `useMemo` 依赖 `queries`（`useQueries` 每次返回新数组）→ `relations` 每次渲染新对象 → `:1084-1099` 的 `tableColumnsDef` 依赖它 → **整表列定义重建**。`:169-209` 的 `entries` 来自所有 `asyncSelect` 列，`overrides.ts` 统计 `task.schedules` 有 **8 个**，每个都 `?_limit=200`（`:156`）。

- [ ] **Step 1: 写测试**——`relations` 引用变化次数应 ≤ 父渲染次数且在同一次渲染内稳定；进入 `task.schedules` 时请求数 ≤ 3（现状约 9）
- [ ] **Step 2: 先 `useMemo` 出稳定的 `data` 数组再派生 Map**
- [ ] **Step 3: `_limit` 降到 50，或改为"本页出现过的 ID 集合"批量查询**
- [ ] **Step 4: 验证** + Commit

```bash
git add apps/forge-admin/web/src/core/crud
git commit -m "perf(web): stabilize relation maps and batch label lookups"
```

### Task R9: 交互性能门禁

**Files:**
- Create: `apps/forge-admin/web/scripts/check-interaction-budget.mjs`
- Modify: `apps/forge-admin/web/package.json`

**Interfaces:**
- Consumes: R1 基线、R2–R8
- Produces: 超预算退 1

- [ ] **Step 1: 把 R1 的四个场景跑成脚本**（vitest 跑 `tests/perf`，解析 Profiler 输出）
- [ ] **Step 2: 设预算**——切 tab 重渲 ≤ 2、搜索 10 字符 `filterMenuTree` ≤ 2 次、刷新单 Tab 请求增量 = 1、助手首字 < 100ms
- [ ] **Step 3: 接入 CI 与 Task 30 验收**
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/scripts/check-interaction-budget.mjs apps/forge-admin/web/package.json
git commit -m "chore(web): enforce interaction budgets in CI"
```

---

# S10 设计系统一致性（间距 / 字号 / 边框 / 按钮 / 页面骨架）

> 目标不是"换皮"，是把已经存在的 token 骨架变成**可机械强制**的契约。**执行窗口**：D1–D3、D9 在 **Task 1 之后、Task 2 之前**（此时 `main.tsx`/`theme-context` 尚未搬，改动最小）；D4–D8、D10 在 **Task 30 之后**。

## 审计结论（一句话）

体系是好的、组件是好的，**契约是模糊的，而模糊的契约正在被持续违反**——`tokens.css` 只有 8.1 KB 却要为 145 KB CSS 提供刻度，结果 667 处裸 px 里 256 处是 spacing；token 采用率从 `admin-page.css` 的 100% 一路跌到 `shell.css` **14%**、`dashboard.css` **26%**、`storage-policy.css` **0%**，而前两个正是每屏可见的外壳与首页。

## 设计健康度基线

`Method: dual-source (A: design-audit 子代理 · B: detect.mjs CLI)；浏览器叠加层未跑 —— 无运行中的 dev 栈`

| # | 启发式 | 分 | 关键问题 |
|---|---|---|---|
| 1 | 系统状态可见性 | 2 | 13 个文件没有任何空/错/载状态；助手流式回复期间界面完全无输出 |
| 2 | 系统与真实世界匹配 | 3 | 面向运维的标签做得不错，个别内部术语外泄 |
| 3 | 用户控制与自由 | 3 | 有取消/关闭/回收站，但"刷新 Tab 会清空全站缓存"违反直觉 |
| 4 | 一致性与标准 | **1** | 3 套空状态、6 种焦点环、3 种删除按钮形态、圆角 4 vs 5、667 处裸 px |
| 5 | 错误预防 | 3 | 破坏性操作有确认、有乐观锁；必填标记三种策略并存 |
| 6 | 识别优于回忆 | 3 | 行操作带文字、有命令面板与面包屑 |
| 7 | 灵活性与效率 | 3 | 快捷键、批量操作、列表视图保存、悬停预热都在 |
| 8 | 美学与极简 | 2 | 10/11px 说明文字低于 12px 下限；`font-weight:650` 28 处（中文下不生效） |
| 9 | 错误恢复 | 2 | 有 `AdminState` 错误态，但 17 个页面直用 AntD `Result`/`Empty`，措辞不统一 |
| 10 | 帮助与文档 | 2 | 应用内缺少上下文帮助 |
| **合计** | | **24/40** | **Acceptable（20–27）** |

**认知负荷**：8 项清单中失败 3 项（最简选项、视觉层级、渐进披露）→ 中等，需处理。CRUD 工具栏同时暴露的动作与关系列超过 4 项。

**主要角色红旗**：Sam（键盘/低视力）——6 种焦点环、10/11px 文本、焦点语义不一；Alex（重度用户）——无虚拟滚动、翻页可到 100 行、刷新 Tab 触发全站重取。

## 必须先修的四处契约矛盾（D1 的依据）

| 维度 | DESIGN.md 声明 | `tokens.css` | `main.tsx` theme |
|---|---|---|---|
| Radius | `3 / 5 / 8 / 12 / pill` | `-xs:3` `-sm:5` `-md:8` `-lg:12` | `borderRadius:4` `-LG:8` `-SM:3` |
| Control height | `24 / 32 / 40` | `-h-lg:` **38px** | `controlHeight: 紧凑?28:32`、`controlHeightLG: 紧凑?36:40` |
| Page padding | `18–28` | `--fa-page-padding:18px`、`-lg:28px` | `Card.paddingLG: 18` |
| Type | `12/13/14/16/20/24` | 另多一级 `--fa-font-display: 2.75rem` | — |

即：**4px 圆角不在刻度里；28 / 36 / 38 三个高度值不在刻度里；18 / 28 的页面内边距不在 space 刻度里。**

## 不要动的部分（审计确认已做对）

`DIALOG_WIDTHS` 的 8 个语义化宽度；暗色**单点真源**架构（20 个 CSS 文件里 `[data-theme="dark"]` 出现 0 次，全走 `tokens.css`）；`1px solid var(--fa-border)` 的边框体系（41 处一致）；表格骨架与真实行同高；表格密度 40/44/13/12；`admin-page.css` 的 100% token 采用（**修复目标就是让别的文件变成它这样**）；按钮基线克制（235 个 Button 里 primary 仅 48）；平台字体栈（零 webfont 请求）。

---

### Task D0: 设计基线快照

**Files:**
- Create: `docs/superpowers/baselines/2026-12-10-frontend-design-health.md`
- Create: `apps/forge-admin/web/tests/design/design-health-baseline.test.ts`

**Interfaces:**
- Consumes: 无
- Produces: 可复跑的 10 项启发式证据（每项指向具体的可测量事实），作为 D10 的对照

- [ ] **Step 1: 把上面"设计健康度基线"的 24/40 与逐项依据落成文档**
- [ ] **Step 2: 写成一个可断言的测试**——每项启发式至少绑定一条机器可验的事实（例：一致性项绑定"裸 spacing 计数"，状态可见性项绑定"未使用 `AdminState` 的页面数"）
- [ ] **Step 3: Commit**

```bash
git add docs/superpowers/baselines/2026-12-10-frontend-design-health.md apps/forge-admin/web/tests/design
git commit -m "docs(web): record the design health baseline"
```

### Task D1: token 与 AntD theme 对齐

**Files:**
- Modify: `apps/forge-admin/web/src/styles/tokens.css`
- Modify: `apps/forge-admin/web/src/main.tsx`（`ConfigProvider` theme）
- Modify: `apps/forge-admin/web/DESIGN.md`（刻度表）
- Create: `apps/forge-admin/web/tests/styles/token-contract.test.ts`

**Interfaces:**
- Consumes: 无
- Produces: `--fa-radius-sm: 4px`、`--fa-control-h-lg: 40px`、新增 `--fa-space-7: 32px`、`--fa-weight-*`、`--fa-leading-*`、`--fa-focus-ring`；theme 的 `borderRadius*`/`controlHeight*` 与 tokens 一一相等

- [ ] **Step 1: 写契约测试**——解析 `tokens.css` 与 `main.tsx`，断言 `borderRadius ↔ --fa-radius-sm`、`borderRadiusSM ↔ --fa-radius-xs`、`borderRadiusLG ↔ --fa-radius-md`、`controlHeight* ↔ --fa-control-h-*` 逐项相等
- [ ] **Step 2: 跑测试，确认在 4 处矛盾下失败**
- [ ] **Step 3: 改 token 与 theme**（`-sm: 5→4`；`-h-lg: 38→40`；`controlHeight` 28/32 与 `controlHeightLG` 36/40 收敛到刻度）
- [ ] **Step 4: 同步 `DESIGN.md` 的刻度表**（补 4px 圆角与 32/40 高度，删掉不存在的 5px）
- [ ] **Step 5: 验证** + Commit

```bash
git add apps/forge-admin/web/src/styles/tokens.css apps/forge-admin/web/src/main.tsx apps/forge-admin/web/DESIGN.md apps/forge-admin/web/tests/styles
git commit -m "fix(web): align design tokens with the antd theme contract"
```

### Task D2: 修 5 处暗色模式硬缺陷

**Files:**
- Modify: `apps/forge-admin/web/src/styles/shell.css:846`
- Modify: `apps/forge-admin/web/src/styles/messaging.css:58,129,131,157`
- Modify: `apps/forge-admin/web/src/styles/integrations.css:193,296,297`
- Modify: `apps/forge-admin/web/src/styles/tokens.css`（新增警示色 token）

**证据**：`shell.css:846` `.fa-iframe-frame { background: #fff }` —— 暗色下整块白屏；`messaging.css` 四处 `var(--ant-color-*, #回退值)`，而 `--ant-color-*` **不是标准 Ant token 名**，回退值恒生效（纯白/浅灰/AntD 蓝 `#1677ff`，与品牌橙 `#c45d2f` 冲突）；`integrations.css` 三个警示黄无暗色变体。

- [ ] **Step 1: 加视觉回归用例**（暗色下断言这三处的计算样式不等于 `#fff` / `#1677ff`）
- [ ] **Step 2: 替换为 `var(--fa-surface)` / `var(--fa-border)` / `var(--fa-brand)`**
- [ ] **Step 3: 警示黄建 `--fa-warn` / `--fa-warn-bg`，两套主题各一份**
- [ ] **Step 4: 验证** + Commit

```bash
git add apps/forge-admin/web/src/styles
git commit -m "fix(web): remove light-only literals that break dark mode"
```

### Task D3: 焦点环统一为 2px

**Files:**
- Modify: `apps/forge-admin/web/src/styles/{shell,forms,settings,login,dashboard}.css`

**证据**：焦点环有 **6 种实现**——`0 0 0 1px`（settings.css:99、shell.css:726）、`2px`（forms.css:221、shell.css:881、settings.css:76）、`3px`（login.css:137、shell.css:1529）、`4px`（dashboard.css:93/98）、`outline: 2px`（shell.css:31/1256）、`outline: 1px`（shell.css:416）。而 DESIGN.md:107 只承诺一种：**visible 2px primary outline**。

- [ ] **Step 1: 写测试**——所有含 `0 0 0 Npx` 的规则，N 必须等于 2 且颜色为 `var(--fa-primary)`；`outline` 只能用 `var(--fa-focus-ring)`
- [ ] **Step 2: 逐处替换为 `var(--fa-focus-ring)`**
- [ ] **Step 3: 人工键盘走查**（Tab 遍历登录页、表格、抽屉、菜单）
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/styles
git commit -m "fix(web): unify focus rings to the documented 2px primary outline"
```

### Task D4: `shell.css` + `dashboard.css` 的 spacing 清零

**Files:**
- Modify: `apps/forge-admin/web/src/styles/shell.css`（49 处 spacing 裸值，采用率 14%）
- Modify: `apps/forge-admin/web/src/styles/dashboard.css`（48 处，采用率 26%）
- Modify: `apps/forge-admin/web/src/styles/{storage-policy,dialogs}.css`（0% 采用）

**证据**：最恶劣的几处——`dashboard.css:157` `padding: 13px 14px`（13 与 14 相差 1px，肉眼不可辨的噪音）、`:260` `18px 20px`、`:314` `margin: 10px -8px 0 -2px`（负边距硬编码）、`shell.css:1192` `padding: 0 7px 0 11px`（左右差 4px，视觉重心偏移）、`:1437` `0 9px`、`:1518` `gap: 7px`。

非 4px 网格的 spacing 共 **92 处**（6px×28、10px×25、3px×11、14px×8、18px×7、7px×4、5px×4、9px×2、11px×2、13px×1）。

- [ ] **Step 1: 建对照表**——先列出每个文件每一处裸值 → 目标 token 的映射，人工过一遍（避免机械替换改变布局比例）
- [ ] **Step 2: 替换 `shell.css`**，重跑视觉走查（侧边栏、页签、页头、命令面板）
- [ ] **Step 3: 替换 `dashboard.css`**，重跑首页走查
- [ ] **Step 4: 替换 `storage-policy.css` / `dialogs.css`**
- [ ] **Step 5: 验证**（间距相关视觉回归 + 无横向溢出）
- [ ] **Step 6: Commit**

```bash
git add apps/forge-admin/web/src/styles
git commit -m "style(web): move shell and dashboard spacing onto the token scale"
```

### Task D5: 字重与 caption 字号收敛

**Files:**
- Modify: `apps/forge-admin/web/src/styles/*.css`（28 处 `650`）
- Modify: `apps/forge-admin/web/src/styles/*.css`（13 处 10px/11px caption）

**证据**：`font-weight: 650` 出现 **28 次**（`admin-page.css:26`、`ai.css` 16 处、`dashboard.css:29/217/295`、`integrations.css` 4 处、`command-palette.css:23`、`login.css:61/166`、`tables.css:372`）。Segoe UI Variable 支持可变字重，但 **PingFang SC / Microsoft YaHei 在 650 会回退到 600 或 700**——28 处等于制造了 6 组"看起来一样但代码不同"的层级。

caption 角色有 **4 种字号**（10px×8、0.625rem×4、0.6875rem×5、11px×3），DESIGN.md 的下限是 12px。

- [ ] **Step 1: 写测试**——`font-weight` 只允许 `var(--fa-weight-*)`；`font-size` 只允许 `var(--fa-font-*)`
- [ ] **Step 2: 650 → 600**
- [ ] **Step 3: caption 统一到 `--fa-font-xs`（12px）**
- [ ] **Step 4: 行高从 17 种收敛到 4 级 token**
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/styles
git commit -m "style(web): drop the non-rendering 650 weight and lift captions to the 12px floor"
```

### Task D6: 空/错/载状态收敛到 `AdminState`

**Files:**
- Modify: 13 个无状态组件文件的页面（`AssistantPage`、`IntegrationsPage`、`PaymentOperationsPage`、`UploadBoundaryForm`、`UploadPolicyDrawer` 等）
- Modify: 17 个直用 AntD `Empty`/`Result`/`Skeleton` 的页面（AI 模块全部、`PaymentConfigPage`、`KbPage`、`McpPage` 等）
- Create: `apps/forge-admin/web/tests/ui/admin-state-coverage.test.ts`

**证据**：同一产品里**三套并存**——`AdminState`（9 文件）、AntD 原生（17 文件）、**完全没有**（13 文件）。

- [ ] **Step 1: 写覆盖率测试**——每个页面模块必须 import `{ AdminState }` 或 `{ AdminPage }`（薄包装器进 allowlist）
- [ ] **Step 2: 逐页替换**（每 5 页一次提交）
- [ ] **Step 3: 人工走查空数据与请求失败两种状态**
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src apps/forge-admin/web/tests/ui
git commit -m "style(web): converge empty, error and loading states on AdminState"
```

### Task D7: 按钮层级规范化

**Files:**
- Modify: `apps/forge-admin/web/src/modules/**/page.tsx` 与 `core/crud/toolbar-actions.ts`
- Modify: `apps/forge-admin/web/src/modules/ops/jobs/page.tsx`（图标无文字）

**证据**：
- 同一"删除"语义 3 种形态：`crud-page` 批量删除用 `default+danger`、`files.tsx:352` 行删除用 `link+small+danger`、`inbox.tsx:504` 详情删除用 `default+danger`
- 行操作尺寸不一致：AI 模块 6 页全 `size="small"`，`crud-page` 的 option 列用默认尺寸 → **同屏高度差 8px**
- `jobs.tsx:233` `<Button type="link" icon={...}>` 无文字，违反 DESIGN.md:95
- 7 个文件同一 toolbar 内 >1 个 primary（`ModelsPage` 3 个）
- `toolbar-actions.ts:37-43` 的 `{priority:"primary", danger:true}` 被 `ActionOverflow.tsx:63` 静默降级为 `default`——逻辑对但反直觉

- [ ] **Step 1: 定义三档按钮语义并写进 DESIGN.md**：主操作 = 每工具栏 1 个 `primary`；行内操作 = `link + small` + 文字；破坏性 = `danger`（永不 `primary`）
- [ ] **Step 2: 按三档逐页对齐**
- [ ] **Step 3: 给 `jobs.tsx` 补文字标签**
- [ ] **Step 4: 把 `priority + danger` 的降级逻辑显式化**（改名或加注释，别让读代码的人误判）
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src apps/forge-admin/web/DESIGN.md
git commit -m "style(web): codify button tiers and fix delete-action inconsistency"
```

### Task D8: 表单一致性

**Files:**
- Modify: `core/crud/fields/*`、`modules/**/page.tsx`、`modules/profile/page.tsx:297`

**证据**：必填标记有 **3 种策略**并存——`requiredMark="optional"`（`crud-page.tsx:1593`、`ProviderWorkbench.tsx:364`）、`requiredMark={false}`（`login.tsx:290`、`LockScreen.tsx:42`）、其余 30+ 处默认显示 `*`；`profile.tsx:297` 用内联 `style={{maxWidth:420}}` 绕过 `DIALOG_WIDTHS`。

- [ ] **Step 1: 定一种策略**（建议统一 `requiredMark="optional"`，因为必填是少数）
- [ ] **Step 2: 逐表单对齐**
- [ ] **Step 3: 内联 420px 换成 `DIALOG_WIDTHS` 里的命名常量**
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src
git commit -m "style(web): unify required-field marking and form widths"
```

### Task D9: 设计门禁（先 warn + 基线）

**Files:**
- Create: `apps/forge-admin/web/scripts/check-design-tokens.mjs`
- Modify: `apps/forge-admin/web/package.json`（`check:design`）
- Create: `docs/superpowers/baselines/2026-12-10-frontend-design-baseline.json`

**Interfaces:**
- Consumes: D1
- Produces: 10 条可机械判定的规则，当前以 warn 上报违规计数

规则（对应审计的 R1–R12，取可无争议执行的 10 条）：

| # | 规则 | 当前违规 |
|---|---|---|
| 1 | `styles/*.css`（除 tokens）禁止裸 `px`/`rem` 的 `padding/margin/gap` | 256 |
| 2 | `font-size` 只能用 `var(--fa-font-*)` | 22 |
| 3 | `border-radius` 只能用 `var(--fa-radius-*)` 或 `50%` | 7 |
| 4 | `font-weight` 只能用 `var(--fa-weight-*)` | 69 |
| 5 | 色值字面量只允许出现在 `tokens.css` | 13 |
| 6 | `0 0 0 Npx` 的 N 必须为 2 且色为 `var(--fa-primary)` | 8 |
| 7 | 禁止 `var(--ant-`（非标准 Ant 变量名） | 4 |
| 8 | `tokens.css` 与 `main.tsx` 的圆角/高度/字号逐项相等 | 4 |
| 9 | 页面模块必须用 `AdminPage` 或 `AdminState` | 13 |
| 10 | 同一 toolbar 内 `type="primary"` ≤ 1 | 7 |
| 11 | 禁止 `transition` 作用于 `width`/`height`/`padding`/`margin` | 2 |

- [ ] **Step 1: 写脚本 + 基线**（跑一次，把 10 个计数写进基线 JSON）
- [ ] **Step 2: 接入 `check:design`**
- [ ] **Step 3: Commit**

```bash
git add apps/forge-admin/web/scripts/check-design-tokens.mjs apps/forge-admin/web/package.json docs/superpowers/baselines/2026-12-10-frontend-design-baseline.json
git commit -m "chore(web): add design token gate in warn mode with baseline"
```

### Task D10: 违规清零 + 门禁转 error

**Files:**
- Modify: `apps/forge-admin/web/src/styles/*.css`
- Modify: `apps/forge-admin/web/scripts/check-design-tokens.mjs`（warn → error）
- Modify: `apps/forge-admin/web/DESIGN.md`

- [ ] **Step 1: 按规则逐条清零**（优先 1/2/3/5/8 五条，共约 300 处，纯替换、零视觉风险）
- [ ] **Step 2: 转 error，接入 CI**
- [ ] **Step 3: 反向验证**——临时在 `shell.css` 加 `padding: 13px`，`check:design` 必须失败
- [ ] **Step 4: 最终验收**（六项门槛 + 三条 perf 门禁 + `check:design`）
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src/styles apps/forge-admin/web/scripts/check-design-tokens.mjs apps/forge-admin/web/DESIGN.md
git commit -m "style(web): clear token violations and enforce the design gate"
```

### Task D11: 可访问性纵深

**Files:**
- Modify: `apps/forge-admin/web/src/styles/tokens.css`（对比度不达标的文字色）
- Modify: `apps/forge-admin/web/src/ui/*`、`apps/forge-admin/web/src/layout/*`（图标按钮的 `aria-label`）
- Create: `apps/forge-admin/web/tests/a11y/contrast-and-targets.test.ts`

**依据**：Sam 角色的红旗——6 种焦点环（D3 修）、10/11px 文本低于 12px 下限（D5 修），以及尚未验证的对比度与触达尺寸。

- [ ] **Step 1: 写测试**——`--fa-text-3` 在 `--fa-surface` 与 `--fa-card-bg` 上的对比度 ≥ 4.5:1（两套主题各算一次）；所有可点击元素的可视高度 ≥ 32px；纯图标按钮必须有 `aria-label`
- [ ] **Step 2: 调整不达标的色值**（只调 token，不逐处改 CSS）
- [ ] **Step 3: 键盘走查六条主流程**（登录、列表筛选、打开详情抽屉、提交表单、切换 Tab、登出），记录焦点顺序是否合理
- [ ] **Step 4: 加 `prefers-reduced-motion` 支持**
- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src apps/forge-admin/web/tests/a11y
git commit -m "fix(web): meet AA contrast and target-size floors"
```

### Task D12: 动效性能

**Files:**
- Modify: `apps/forge-admin/web/src/styles/dashboard.css:419`
- Modify: `apps/forge-admin/web/src/styles/shell.css:99`

**证据**：detect.mjs 报 `layout-transition` ×2——`dashboard.css:419` 与 `shell.css:99` 都在对 `width` 做过渡，会触发布局抖动；侧栏折叠是高频交互，这一处会直接体现为"折叠时卡一下"。

- [ ] **Step 1: 把宽度过渡改为 `transform` 或 `grid-template-rows`**
- [ ] **Step 2: 跑 detect.mjs，确认 0 条 `layout-transition`**
- [ ] **Step 3: 人工确认侧栏折叠与仪表盘图表动画不掉帧**
- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web/src/styles
git commit -m "perf(web): stop animating layout properties in shell and dashboard"
```