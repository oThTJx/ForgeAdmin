---
audience: developer
status: active
title: Frontend（Forge Admin 产品 UI）
---

# Frontend（Forge Admin 产品 UI）

`apps/forge-admin` 是独立产品。前端是**单一** Ant Design Pro SPA（`:5180`），与同一套 REST + HttpOnly Cookie 会话契约对接。没有第二套 `web-*` 壳，也没有根 `packages/`。

功能覆盖：登录/验证码、动态菜单、RBAC 按钮权限、i18n、系统页、orders/CRM、字段级筛选、带筛选条件的保存视图、Excel 导入导出、回收站、批量删除、乐观锁、通知、多标签、主题。

## 前端运行时基线

- React / React DOM 19.x
- React Router 7 Data Router（`createBrowserRouter` + `RouterProvider`）
- TanStack Query 5
- Ant Design 6 + `@ant-design/pro-components` 3
- Vite 8 / Vitest 5 / TypeScript 6

标签页缓存使用 React 19 `<Activity mode="visible|hidden">`。隐藏页由 React
暂停 Effect，并保留组件状态；不得重新引入手写 `hidden` / `opacity` /
双 rAF 的 keep-alive 补丁。菜单与多标签切换直接更新 React Router 路由，不使用
整页 `viewTransition`：后台已用 React `Activity` 保证切换帧有可见页面，浏览器
级整壳快照只会放大表格页的切换成本。不得通过 CSS 动画掩盖路由替换空帧。升级
React、Router 或 Ant Design 时必须按整套 peer 矩阵验证，禁止只单向
升级其中一个包。

生产构建把 chunk 划分交给 Vite / Rollup 的静态分析与动态 import，不按 npm
package 手写 `manualChunks`。按包分组会把所有路由使用到的 Ant Design / Pro
代码提前塞进首屏预加载；路由级页面依赖必须保留为可延迟加载的原生 chunk。

页面异步资源使用 TanStack Query。query key 必须包含页码、页大小、已提交筛选
条件和其他会改变响应的业务输入；不得再为同一资源建立第二套内存缓存、竞态序号
或手写失效表。`useAsyncResource` 只负责把 TanStack Query 状态适配为 Admin
的首次加载 / 可见刷新 / 静默刷新契约。React `Activity` 从隐藏恢复时会重新
订阅 Query observer；QueryClient 默认使用 `refetchOnMount: false`，所以已打开
页签切换不产生隐式请求。首次无数据加载、手动 `refetch`、刷新页签和 mutation
后的 `invalidateQueries` 仍按原行为请求。

所有页面服务端读取统一从 `src/core/query/keys.ts` 取 query key，并使用
`src/core/query/policies.ts` 的数据类别策略。页面组件不得在 `useEffect` 中
调用 `adminApi.*` 或 `client.get` 获取展示数据；登录引导、验证码、签名上传、
AI 对话和显式命令型调用属于例外，必须在调用处标注
`query-boundary-exception:`。分页 ProTable 必须通过
`src/core/query/pro-table.ts` 的 `useProTableCache` 读取；显式刷新先清对应
缓存前缀再 reload。`npm run check:query-boundaries` 是结构性门禁。

CRUD `ProTable` 只保留展示层控制器（树模式、行操作与保存视图）。列表读取、
分页/筛选/排序键、失效和关联选项都使用 TanStack Query；不得再引入独立内存缓存
或控制器内竞态序号。关闭标签、登出和 401 通过 `query-cache` 统一清理页面数据。

## 领域 DTO 与动态边界

模块级 Admin API 的 DTO 按域定义（AI、payment、integrations），页面和
`core/http` 不维护 `Record<string, unknown>` 适配层；Rust 侧同名 typed serde
DTO 是唯一线形状。仅 schema-derived 动态 CRUD 记录、SSE/工具事件 payload
继续使用 `unknown`，并在单一入口做类型守卫。Saved views 直接消费服务端
`SavedView`（`visibility`、`schema_version`、时间戳），不做 legacy alias
回填。

## 产品前端布局

```text
apps/forge-admin/web/          # 唯一前端 package
  src/
    app/                       # 装配：bootstrap、AuthProvider、路由
    layout/                    # Admin shell（侧栏、页签、顶栏）
    ui/                        # 共享 UI（CRUD 表面、SlotRenderer、…）
    runtime/                   # registry、manifest、query-client、页签
    core/                      # HTTP/鉴权/资源派生/i18n/CRUD hooks
    modules/                   # 一页一目录：<域>/<页>/{meta.ts,page.tsx}
    spec/                      # Admin 契约：admin-schema.json + 生成类型
```

| 层 | 路径 | 职责 |
|----|------|------|
| 契约 | `src/spec` | 后端导出的 `admin-schema.json`、`ADMIN_SCHEMA_CHECKSUM`、生成类型 |
| 核心 | `src/core` | HTTP 客户端、鉴权、菜单、`deriveResources`、i18n、CRUD hooks |
| 运行时 | `src/runtime` | registry（由生成的 `bundled-pages.ts` 清单驱动）、manifest、query-client、页签生命周期 |
| UI / 布局 | `src/ui`、`src/layout` | CRUD 表面、共享控件、Admin shell |
| 页面 | `src/modules` | 按域落页：`meta.ts` + `page.tsx` |
| 装配 | `src/app` | 入口、AuthProvider、路由树 |

导入使用产品内别名：`@/spec`、`@/core`、`@/runtime`、`@/modules`、`@/ui`、`@/layout`、`@/app`。禁止根目录 `packages/`，禁止再引入 `@forge/admin-*` workspace 包。层间方向由 `pnpm --filter forge-admin-web run check:layers`（dependency-cruiser error 模式）强制。

资源表由 `admin-schema.json` + i18n 字典派生（`src/core/resources/derive.ts`）；per-resource override 仅用于自定义 cell / route。

后端归属：全部 Module 在 `crates/modules/<kind>/forge-module-*`（id `forge.module.*`）；Admin 只是 Profile 宿主。任何 `plugins/` / `extensions/` / `capabilities/` 路径禁止存在。见 [STANDARDS.md](STANDARDS.md)。

规则：

1. **内部分层**：`app → layout → ui → runtime → core → spec`；页面在 `modules/`；不要把资源定义、i18n、HTTP 客户端散落到页面文件里重复实现。
2. **schema checksum**：`src/runtime/manifest.ts` 必须导出 `schemaChecksum: ADMIN_SCHEMA_CHECKSUM`。
3. **菜单契约**：服务端 `component_key` 必须存在于对应 `src/modules/**/meta.ts`（由 `runtime/bundled-pages.ts` 静态清单激活，清单随 SKU 的导出 schema 生成）。
4. **验收**：`pnpm --filter forge-admin-web run check:layers` + `node scripts/check-admin-frontends.mjs` + `scripts/check-frontend-isolation.sh`（或 `.ps1`）+ `pnpm` lint/typecheck/test/build。本地 Playwright 辅助脚本（`apps/forge-admin/web/scripts/ui-*.mjs`）默认不是 CI 门禁；在 Admin stack 已启动时设 `REQUIRE_E2E=1` 可经 `scripts/check-standards.ps1` 跑黄金路径（`e2e-admin.ps1` / `.sh`）。
5. **弹窗选择**：新建/编辑短表单用 `Modal`，长表单与详情用 `Drawer`，确认用 `Popconfirm` / `modal.confirm`；宽度取 `src/core/platform/dialogs.ts` 的 `DIALOG_WIDTHS`，页面直接选 `CrudModalPage` / `CrudDrawerPage`，细则见 [STANDARDS.md](STANDARDS.md) §4.8。
6. **数据加载契约**：初始无数据只显示同形骨架，不显示空文案或零值；同一数据的后台静默刷新不抬 loading；翻页、筛选、手动刷新等非静默请求保留现有布局，但延迟 150ms 后必须给出 loading；新请求开始时清除上一请求错误。请求卸载后才返回时不得写缓存。数据页通过 `content → page body → tab pane → table card` 的 flex 链铺满内容区剩余高度，数据多时再由行数自然撑高；纵向滚动由内容区负责，禁止再用 `scroll.y = pageSize × rowHeight` 固定表体视口，横向溢出仍由表格局部处理。
7. **页签生命周期**：外壳立刻稳定；已挂载页签通过 React `Activity` 保留组件状态并暂停隐藏页 Effect；每个 `.fa-tab-pane` 是独立滚动容器，切换后恢复该页签自己的滚动位置；关闭或刷新页签时同时丢弃跨挂载资源缓存，重开从空表加载，避免先显示旧数据；菜单/权限刷新后，已打开但不再允许的页签会被清理；路由页立即进入页签列表，页面 registry 与 preloader 共用加载状态；`PageSkeleton` 用于未解析的 lazy chunk、菜单 boot 和首屏数据尚未到达的复合仪表盘。lazy chunk 失败后“重试”必须重置失败状态并重新加载 chunk。
8. **底部版权条**：内容列底部固定使用统一的 MIT copyright footer，链接到仓库 LICENSE；footer 不参与页面数据高度计算，窄屏保持单行并在安全区内收口。

## 本地开发

```bash
pnpm install
# 一次性：Postgres(55432) + API(3020) + Vite(:5180)
# Set PG_BIN to your PostgreSQL bin directory when it is not on PATH
# (examples: C:\Program Files\PostgreSQL\16\bin, /usr/lib/postgresql/16/bin).
# If psql / pg_isready are already on PATH, omit PG_BIN.
bash scripts/dev-admin-stack.sh
```

单独启动：

```bash
pnpm dev            # web :5180
```

登录：`admin` / `FORGE_ADMIN_PASSWORD`（dev stack 默认 `Admin12345`，`FORGE_CAPTCHA=off`）。

更新 Admin schema 类型：

```bash
cargo run -p forge-admin-server --bin export-admin-schema -- apps/forge-admin/web/src/spec/admin-schema.json
pnpm generate:admin-spec
```

## 质量门

```bash
pnpm lint
pnpm typecheck
pnpm test
pnpm build
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-frontend-isolation.ps1   # or bash scripts/check-frontend-isolation.sh

# 需要 dev-admin-stack.sh 已运行；UI_EDGE / UI_CHROME 指向 Chrome/Edge/Chromium
bash scripts/e2e-admin.sh
# 或 Windows：
powershell -File scripts/e2e-admin.ps1
CRUD=1 bash scripts/e2e-admin.sh          # CRUD smoke + golden path
GOLDEN=1 bash scripts/e2e-admin.sh         # golden only after smoke
# Golden path: login → dashboard → CRUD → upload → jobs → campaign → audit
# (run above by scripts/e2e-admin.sh as apps/forge-admin/web/scripts/ui-golden-path.mjs;
#  playwright.config.mjs drives the separate `e2e/` specs via `pnpm run test:e2e`)

# 把门禁挂进 standards（stack 必须已起）：
REQUIRE_E2E=1 powershell -File scripts/check-standards.ps1
```

E2E 截图输出到 `.dev/shots`（gitignored）。

## 部署

```bash
docker compose up -d --build
# web :5180 · api :3020
```

镜像：`deploy/Dockerfile.web`；nginx：`deploy/nginx-spa.conf`（CSP、`/api/` → `api:3020`、SPA fallback、20m body）。
