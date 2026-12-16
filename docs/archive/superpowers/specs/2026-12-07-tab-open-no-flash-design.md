> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: 新开标签无闪加载（Chrome-stable + SWR）

**Status:** Draft v2（2026-12-07；审查修订）
**Owner:** Product UI（`apps/forge-admin/web`）
**Mode:** Operate
**Benchmarks:** Ant Design Pro / Arco Pro（外壳先稳、表体转圈）、Linear（stale-while-revalidate）、Chrome/VS Code 多标签（已访问即时切、新开冷启动）
**Inputs:** 用户反馈「接口很快但新开标签会闪；切换不闪」；现有 `TabKeepAlive` / `lazy` registry / `useAsyncResource` / `PageSkeleton`；选项 **C**（外壳立刻出来 + 有缓存先显示旧数据）
**Branch:** `feat/tab-open-no-flash`（不在 `master` 上直接改）

## 1. Objective

新打开一个标签页时，内容区不应出现「整块骨架 → 突然换成真页面」的闪一下。目标观感：

1. **外壳立刻稳定**：`AdminPage` 标题/工具栏、表格外框（或 CRUD 工具栏）在首帧就在。
2. **只在数据区加载**：冷启动时表体 Spin / 行级骨架；有会话缓存时先出旧数据，再静默刷新。
3. **已开标签切换不变**：继续 keep-alive 显隐，零闪。

不改 Module / Bundle / Profile；不引入 React Query / SWR 库；不新建第二 `web-*`。

## 2. Decisions

| # | 问题 | 选择 |
|---|------|------|
| Q1 | 产品目标 | **C**：Chrome-stable + 会话级 stale-while-revalidate |
| Q2 | 闪的根因 | 新标签冷挂载：`lazy` Suspense 全页骨架 + 多页 `initialLoading` 整块替换表体；无跨挂载数据缓存 |
| Q3 | 缓存形态 | **内存会话缓存**（模块级 Map + TTL），对齐 `menu-cache` 的「先画再刷」语义；不写 localStorage |
| Q4 | 冷启动无缓存 | 仍画外壳 + 数据区 loading；**禁止**用 `PageSkeleton` / 整卡 `TableSkeleton` 替换整页 children |
| Q5 | Suspense | 保留按 archetype 的 `PageSkeleton` 仅作 **chunk 未到** 的占位；点击导航时强制 prefetch，缩短这段窗口 |
| Q6 | CRUD | ProTable 已基本 chrome-stable；补 **list 查询结果写入同一缓存**，关标签再开可先出旧行 |
| Q7 | AI policy 等特例 | `useAiPolicy` 纳入同一缓存约定或最小对齐；不单独造第二套 SWR |
| Q8 | 实现路径 | 共享 `resource-cache` + 扩展 `useAsyncResource` + 批量改页面门禁；必要时小重构，不散落特判 |

## 3. Non-goals

- 改鉴权门禁 / 整壳首屏 boot（`Authenticated` → menu）——那是整页问题，不在本轮。
- 持久化列表到 `localStorage` / IndexedDB。
- 引入 `@tanstack/react-query`、`swr` 等新依赖。
- 去掉 `lazy()` 改全量同步打包。
- 为每个业务页单独设计过渡动画。
- 改变 keep-alive「未访问过的恢复标签不预挂载」策略（仍按 `tab-visits`）。

## 4. Current behavior（证据）

```mermaid
sequenceDiagram
  participant User
  participant TabKeepAlive
  participant Suspense
  participant Page
  participant API

  User->>TabKeepAlive: 新开标签
  TabKeepAlive->>Suspense: lazy Comp 未就绪
  Suspense-->>User: PageSkeleton（整块）
  Suspense->>Page: chunk 就绪挂载
  Page->>Page: initialLoading=true
  Page-->>User: 再换 TableSkeleton / 空表
  Page->>API: fetch
  API-->>Page: data
  Page-->>User: 真内容（观感=闪）
```

关键路径：

- [`TabKeepAlive.tsx`](../../../apps/forge-admin/web/src/layout/TabKeepAlive.tsx)：`Suspense fallback={<PageSkeleton …/>}`；已访问 pane `display:none` 切换不闪。
- [`registry.tsx`](../../../apps/forge-admin/web/src/registry.tsx)：几乎全部 `lazy()`；hover prefetch 已有，点击未强制。
- [`use-async-resource.ts`](../../../apps/forge-admin/web/src/shell/use-async-resource.ts)：无跨挂载缓存；`initialLoading = !loaded && !error`。
- 多页：`resource.initialLoading ? <TableSkeleton/> : <Table/>`（sessions / members / audit / files / jobs / messaging / runs / integrations / AI…）；`dicts.tsx` 甚至 early-return `PageSkeleton`。

## 5. Target behavior

```mermaid
sequenceDiagram
  participant User
  participant TabKeepAlive
  participant Cache
  participant Page
  participant API

  User->>TabKeepAlive: 新开标签（prefetch 已起）
  TabKeepAlive->>Page: 尽快挂载 Comp
  alt 缓存命中
    Cache-->>Page: stale data
    Page-->>User: 外壳+旧数据（可轻量 refreshing）
    Page->>API: silent reload
    API-->>Page: fresh
    Page-->>User: 原地更新
  else 缓存未命中
    Page-->>User: 外壳+空表体 loading
    Page->>API: fetch
    API-->>Page: data
    Page->>Cache: write
    Page-->>User: 表体填数（无整页替换）
  end
```

### 5.1 Chrome-stable 规则

1. 页面挂载后**永远**渲染 `AdminPage`（或 CRUD 等价壳）的 title / extra / 工具栏。
2. `initialLoading` **不得**用于替换整页 `children`；最多作用于**数据卡片内部**（优先用 Ant `Table`/`Spin` 的 `loading`，而不是卸载 Table）。
3. `ResourceListBody`：loading 时若已有 rows 则继续显示；无 rows 时允许空态上的 Spin，不得把外壳卸掉。
4. Suspense `PageSkeleton` 仅在 JS chunk 未 resolve 时出现；一旦 Comp 挂载，不再退回全页骨架。

### 5.2 Session resource cache

新建 [`apps/forge-admin/web/src/shell/resource-cache.ts`](../../../apps/forge-admin/web/src/shell/resource-cache.ts)：

| API | 行为 |
|-----|------|
| `readResourceCache<T>(key)` | 未过期则返回 `{ data, at }`，否则 `null` |
| `writeResourceCache<T>(key, data)` | 写入内存 Map |
| `invalidateResourceCache(prefixOrKey)` | 精确或前缀失效（写操作后） |
| `clearResourceCache()` | 登出时清空 |

约定：

- **TTL 默认 60s**（常量 `RESOURCE_CACHE_TTL_MS`）；过期条目读时丢弃。
- Key 为稳定字符串：无分页资源用 `sessions:list` 这类常量；**带分页/筛选的 loader 必须把 page/pageSize/筛选维度编进 key**（例如 `members:list:${page}:${pageSize}`）。筛选项在 remount 会丢、又无法编进 key 的页面（如 audit 表单筛选）**不要**设 `cacheKey`。
- CRUD 用完整 `listPath + query`；树表仅在无 keyword/无 filters 时写入 `?tree=1`，避免污染默认 hydrate。
- 仅存活于页面会话；refresh 整页清空可接受。
- 登出路径调用 `clearResourceCache()`（与 `clearSessionHint` / auth logout 同生命周期）。

### 5.3 `useAsyncResource` 扩展

```ts
useAsyncResource<T>(
  load: () => Promise<T>,
  initial: T,
  handlers?: {
    onError?: (message: string) => void;
    onSuccess?: (data: T) => void;
    cacheKey?: string; // 缺省 = 不走缓存（向后兼容）
  },
)
```

TTL 只走模块常量 `RESOURCE_CACHE_TTL_MS`（不做 per-call `cacheTtlMs`，YAGNI）。

挂载逻辑：

1. 若 `cacheKey` 命中：同步用缓存初始化 `data`，`loaded=true`，`initialLoading=false`，然后 **`reload({ silent: true })`**。
2. 若未命中：保持现有首载；成功后 `writeResourceCache`。
3. 显式 `reload()`（非 silent）仍可翻 `loading`；有数据时页面用 Table `loading`，不用拆掉表格。
4. `initialLoading` 语义收紧为：**无可用数据（含无缓存）且首次请求未结束**。页面层优先不再依赖该字段做条件渲染。

### 5.4 CRUD list 缓存

在 [`crud-page.tsx`](../../../apps/forge-admin/web/src/pages/crud-page.tsx)：

- **挂载 hydrate**：若默认 query（首页 / tree）有缓存，立即 `setListRows` / `setListTotal`（compact 列表首帧有数）。
- **成功写入**：`request` 成功后按 `resource.listPath + queryString` 写入 `{ data, total }`。
- **ProTable 仍每次网络拉取**（不在 `request` 内「先 return 缓存再后台双发」——竞态难测；hydrate + 网络更新足够消除关标签再开的空白闪）。
- **写路径**：创建/更新/删除/批量/导入成功后对该 `listPath` **前缀 invalidate**，再 `reload()`。

### 5.5 Prefetch

- 保留菜单 `onMouseEnter` / `onFocus` prefetch。
- 在 **实际导航**时再调一次 `prefetchComponent`：`AdminLayout` 菜单点击、`CommandPalette` 选中菜单项、`tab-context` 的 `openTab`。

## 6. Page migration contract

所有使用 `useAsyncResource` 的列表页统一改为：

```tsx
<AdminPage title={…} extra={…}>
  <div className="fa-card fa-table-card">
    <Table
      loading={resource.loading && !hasStaleRows}
      dataSource={rows}
      …
    />
  </div>
</AdminPage>
```

规则：

- **删除** `if (resource.initialLoading) return <PageSkeleton/>`。
- **删除** `resource.initialLoading ? <TableSkeleton/> : <Table/>` 三元；统一 `Table`/`卡片` + `loading` 蒙层。
- 传入稳定 `cacheKey`（每资源一个常量字符串）。
- 写操作成功后靠 `reload()` 覆写缓存即可；若先改本地再请求，可先 `invalidateResourceCache(cacheKey)`。

AI policy：挂载读 `ai:policy` 缓存；有 stale 则直接渲染表；无数据时用 Table `loading`，**不要**整卡卸掉换成 `TableSkeleton`（与列表页同一合同）。

## 7. Acceptance

| # | 场景 | 期望 |
|---|------|------|
| A1 | 首次打开无缓存的 sessions | 标题+刷新按钮先出现；表体 loading；无整页骨架二次替换 |
| A2 | 打开 sessions → 关标签 → 60s 内再开 | 立刻出现上次行数据，随后可无感刷新 |
| A3 | 已开两个标签来回切 | 仍无闪（回归） |
| A4 | 菜单点击新页 | Suspense 窗口明显短于「只靠 hover」；最差也只闪一次与页面同构的 chunk 骨架 |
| A5 | 列表删除后重开 | 不见已删行（invalidate 生效） |
| A6 | 登出再登录 | 不出现上一用户列表缓存 |

## 8. Risks / mitigations

| 风险 | 缓解 |
|------|------|
| 展示过期权限数据 | TTL 短 + 写路径 invalidate + 登出 clear |
| ProTable `request` 双发竞态 | 用现有 seq / 以最后一次响应为准；计划内单测缓存 key 稳定性 |
| 大结果集占内存 | 只缓存「当前 query 最近一次」；Map 可设粗上限（例如 32 entries LRU，计划内实现） |
| 页面漏改仍三元骨架 | grep 门禁：`pages/` 与 `admin/modules/` 内禁止 `initialLoading ?` 与 `return <PageSkeleton`（hook 文件可保留 `initialLoading` 字段计算） |

## 9. Docs / verification

- 实现后不改用户手册亦可；可选在 `docs/FRONTENDS.md` 加一句「列表页 chrome-stable + session resource cache」。
- 验证：`pnpm -C apps/forge-admin/web test`（resource-cache + use-async-resource + 抽样页）、`typecheck`、`lint`；人工点开 sessions / users / audit。
