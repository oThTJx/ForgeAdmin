> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: Forge Admin 移动端适配（最佳实践）

**Status:** Draft v2（2026-12-07；按「主流成熟产品 / 允许必要重构」抬高）
**Owner:** Product UI（`apps/forge-admin/web`）
**Mode:** Operate
**Benchmarks:** Ant Design Pro / ProLayout 移动抽屉、Arco Design Pro 顶栏收敛、Shopify Admin / Linear 式筛选抽屉与工具栏优先级、Apple HIG / WCAG 触控目标与安全区
**Inputs:** 现有 shell + `crud-page` + `responsive.css`；`docs/FRONTENDS.md`；Impeccable `adapt`

## 1. Objective

手机浏览器上，Forge Admin 应达到**可日常运营**的成熟后台水准：导航、多标签、列表、筛选、批量、表单提交均顺手，且与桌面**功能对等**。

本轮不是「加几个 `@media` 凑合能用」，而是：

1. 抽出可复用的**窄屏布局原语**（断点、溢出操作、列表卡片、筛选表面、全屏表单壳）。
2. 用原语重构壳层与共享 CRUD，而不是在页面上散落特例 CSS。
3. 特例页只消费原语，禁止再发明第二套断点。

不改 Module / Bundle / Profile 契约；不新建第二 `web-*`；不做原生 App。

## 2. Decisions

| # | 问题 | 选择 |
|---|------|------|
| Q1 | 范围 | 壳层 → 列表 → 表单整轮 |
| Q2 | 成功标准 | 功能对等 + 主流交互质量（非「勉强能点」） |
| Q3 | 多标签 | 保留；窄屏紧凑横滑 + 触控友好关闭/菜单 |
| Q4 | 实现路径 | **共享原语 + 必要重构**（抬高后的方案 1） |
| Q5 | 懒省事 | **禁止**：仅靠 `display:block` 表格、只藏按钮不提供等价入口、忽略安全区/键盘、复制粘贴 media query |

## 3. Non-goals

- 原生 App / 完整 PWA 产品化。
- 视觉重品牌（主题色、字体、侧栏方案保持）。
- 为每个业务页手写独立移动 UI。
- 砍导入/导出/批量/回收站/保存视图/权限按钮。

## 4. Principles（质量条）

1. **Adaptation ≠ scale**：窄屏换交互模型，不缩像素凑合。
2. **Feature parity via progressive disclosure**：能力都在；按优先级外露，其余进标准 Overflow。
3. **One breakpoint contract**：`compact = screens.md === false`（≈768）。CSS 与 JS 必须同一语义；抽 `useCompactLayout()`。
4. **Touch first on compact**：≥44×44、间距可点、不依赖 hover/右键；右键能力必须有 click 菜单等价物。
5. **No page-level horizontal overflow**；内部区域可独立横滑（标签条、必要时表格兜底）。
6. **Safe area + `dvh`**：刘海/底部横条/移动浏览器 chrome 必须计入。
7. **Refactor when the patch would lie**：若 CSS 卡片表破坏选择列/自定义 cell/嵌套结构，改为结构化列表渲染，而不是再堆选择器。

## 5. Shared primitives（允许新建）

建议落在 `apps/forge-admin/web/src/layout/compact/` 或 `src/admin/shell/compact/`（产品 UI 层，不进 framework crates）：

| 原语 | 职责 |
|------|------|
| `useCompactLayout()` | 统一 `md` 断点；订阅 resize；供 Layout/CRUD/Dialog 共用 |
| `ActionOverflow` | 按 `priority: primary \| secondary \| tertiary` 渲染；compact 时 primary 外露，其余 Dropdown「更多」 |
| `FilterSurface` | desktop：ProTable search 区；compact：触发器 + **筛选 Drawer/底部 Sheet**（含查询/重置/已选摘要） |
| `ResourceListBody` | desktop：ProTable 表格；compact：**结构化卡片列表**（title / meta / fields / actions），数据仍走同一 `request` |
| `OverlayShell` | Modal/Drawer 的窄屏策略：表单/详情默认 **全屏 Drawer**；确认类保持居中短 Modal |
| `CompactTabs` 行为层 | 多标签在 compact 下的 sensor、滚动、关闭可见性策略 |

现有 `DIALOG_WIDTHS`、`fa-responsive-table` 可保留为过渡；**验收以原语行为为准**，过渡 CSS 不得成为唯一实现。

## 6. Design by surface

### 6.1 壳层

**导航（对标 ProLayout）**

- 明确 `breakpoint="lg"`（或与 `useCompactLayout` 对齐的受控 collapsed），窄屏侧栏为抽屉。
- 导航成功后**自动关闭**抽屉（成熟后台默认行为）。
- 菜单项触控高度与现有 sider token 对齐并达标 44px。
- 不引入底部 Tab Bar（信息架构仍是深树菜单；强行底栏会丢层级）。

**顶栏**

- Compact 主区：命令搜索（图标按钮）、通知、用户菜单。
- 用户菜单补齐：资料、助手、设置、锁屏、退出；**全屏 = desktop-only**（移动浏览器限制）。
- 语言切换：保留可达；过挤时并入用户菜单或「更多」，不得消失。
- Topbar 与 ProLayout header 在 side/top 两种 `nav` 下都要过同一套 compact 规则。

**多标签（对标桌面 IDE / 成熟 Admin 多页签）**

- 保留横滑卡片条；active tab `scrollIntoView({ inline: "nearest" })`。
- 关闭按钮 compact 下**始终可见**（不依赖 hover）。
- Sensors：引入与横滑共存的 Pointer/Touch 策略（提高 activation distance）；关闭左/右/其他/全部继续由 tab tools Dropdown 提供（已有则强化触控热区）。
- 长按或「更多」提供与桌面右键菜单**同一组**动作（功能对等）。
- 标签条 `overscroll-behavior-x: contain`，避免带动整页横滑。

**内容视口**

- 单一纵向滚动主列；壳层 `overflow-x: clip`。
- 使用 `100dvh` / sticky 顶栏计算内容区，减少「顶栏+标签+筛选」吃掉首屏。
- `padding` 含 `env(safe-area-inset-*)`。

### 6.2 列表 / 筛选 / 工具栏

**筛选（对标 Shopify Admin / 现代 SaaS）**

- Compact：**不要**把十几个表单项硬塞进折叠 search 行。
- 使用 `FilterSurface`：顶栏一颗「筛选」按钮 + 徽标显示激活条件数；点击打开全高或 85% 高 Drawer；内含字段、查询、重置。
- 保存视图 / 列显示：进入 `ActionOverflow` secondary，不删。

**工具栏**

- `ActionOverflow` 固定优先级：`create` = primary；`batchDelete`（有选中时）提升为 primary/danger 外露；export/import/recycle/views = secondary。
- Desktop 可继续平铺；规则由同一组件根据 `compact` 切换，避免两套 `toolBarRender` 逻辑分叉失控。

**列表呈现（相对 v1 的关键升级）**

- **Desktop：** ProTable 表格不变。
- **Compact：** 默认切换到 `ResourceListBody` 卡片列表，而不是把 `<table>` 用 CSS 改成 block：
  - 主字段（资源 title 列或第一可见数据列）作标题。
  - 状态/关键次要字段作 meta。
  - 其余可见列作 `label: value` 网格（复用 column title / `data-label` 语义）。
  - 行操作：底栏按钮组 + Overflow；整卡点击可选「打开详情」（若资源有 detail）。
  - 多选：卡片左侧 checkbox，热区足够；批量条 **sticky bottom**（含安全区），显示已选数与批量动作。
- 树表 / 极宽自定义 cell：优先卡片；若结构无法映射，fallback 为**容器内横滑表格**（仅表格区域横滑，页面不横滑），并在实现计划里点名资源。
- 分页：compact 下大触控；`showSizeChanger` 保留但可进简易选择。

**行操作**

- 所有 `can*` 权限按钮仍渲染；过多时 Overflow；危险动作二次确认保留。

### 6.3 表单 / 抽屉 / 弹窗

**Overlay 策略（对标移动端表单最佳实践）**

- Compact 下创建/编辑/详情：**全屏 Drawer**（`width=100%`，可选 `placement="bottom"` 仅当短表单；默认右侧全屏更利于长表与复杂编辑器）。
- 确认删除等短决策：保持 Modal，宽度 `min(100vw - 32px, 400px)`，按钮全宽堆叠可选。
- `OverlayShell` 统一：圆角/安全区/滚动锁（body scroll lock）、打开时 focus 首个字段。

**表单**

- 已是 `layout="vertical"` 则巩固；grid 单列。
- **Sticky footer**：主按钮 + 取消；`padding-bottom: max(16px, env(safe-area-inset-bottom))`。
- 监听 `visualViewport`（或等价）避免键盘遮挡 footer；做不到完美的浏览器记入验收缺口，但 Chrome/Safari 主流机型要可用。
- Settings / Command Palette：compact 全屏或近全屏；列表区域独立滚动。

### 6.4 特例页

- 字典分栏、Dashboard、Assistant：改为消费同一 compact 断点，**堆叠 / 单列**；不另起断点数字。
- 登录页：巩固已有单列；确保键盘与安全区。

## 7. Architecture / files

| 层 | 路径 |
|----|------|
| 原语 | `src/layout/compact/*` 或 `src/admin/shell/compact/*`（实现时二选一，偏好靠近 shell UI） |
| 壳层 | `AdminLayout.tsx`, `HeaderActions.tsx`, `MultiTabs.tsx`, `shell.css`, `responsive.css` |
| CRUD | `crud-page.tsx`（改为组合原语；允许拆出 `CrudList.tsx` / `CrudFormOverlay.tsx` 降复杂度） |
| 对话框 | `dialogs.css` + `OverlayShell`；`DIALOG_WIDTHS` 仍服务 desktop |
| 特例 | `dictionaries.css`, `dashboard.css`, 相关 page |

**重构许可（明确允许）：**

- 拆分过大的 `crud-page.tsx` 列表/表单/回收站表面。
- 用 `ResourceListBody` 替换纯 CSS `fa-responsive-table` 作为 compact 主路径（CSS 表可降级为 fallback 或删除）。
- `MultiTabs` sensor 与滚动逻辑重构。
- Header 操作收敛到 `ActionOverflow` 或共享 overflow 菜单构建器。

**禁止：** framework → apps 依赖；第二套路由壳；手写第二份 Seam/菜单。

## 8. Testing / acceptance

**Compact（375 / 390 / 430，竖屏 + 一次横屏抽检）**

1. 登录后无页面级横溢。
2. 汉堡打开菜单 → 进入用户/角色等 CRUD → 抽屉自动关闭。
3. 多标签：打开 ≥3 个页签，可横滑、可关闭、可「关闭其他」；active 可见。
4. 筛选：打开 FilterSurface，设条件，徽标正确，列表刷新；重置清空。
5. 工具栏：新建外露；导入/导出/回收站经「更多」可达。
6. 卡片列表：可读、可多选、批量条可用、行内编辑/删除可达。
7. 新建/编辑全屏 Drawer：填表、键盘弹出后仍能提交。
8. 通知、设置、锁屏、退出均可达。

**Desktop（≥992）**

- 侧栏、多标签拖拽、ProTable 平铺工具栏、对话框宽度与改前一致（允许像素级整理，禁止功能回退）。

**工程**

- `pnpm lint` / `pnpm typecheck`；相关单测若有原语则补齐。
- 可跑时抽检 e2e；新增至少 1 条 compact 冒烟（若 Playwright 环境稳定），否则脚本化 DevTools 验收步骤写入 plan。

## 9. Risks

| 风险 | 缓解 |
|------|------|
| 卡片列表与自定义 render 不完全兼容 | 列元数据约定 title/meta；未知 render fallback 文本或横滑表 |
| `crud-page` 拆分回归 | 先抽原语、再接线、桌面冒烟锁行为 |
| Filter Drawer 与 ProTable search 双状态 | 单一 filters 状态源；Form 实例共享或受控同步 |
| 键盘/viewport 碎片 | visualViewport 适配 + 真机抽检；缺口写入验收说明 |
| 范围膨胀 | 严格按 §10 顺序；特例页只做堆叠，不做信息架构重做 |

## 10. Implementation order

1. **原语骨架**：`useCompactLayout`、`ActionOverflow`、`OverlayShell`（含安全区）。
2. **壳层接线**：ProLayout 抽屉关闭、Header 收敛、MultiTabs 触控/横滑/关闭可见性。
3. **FilterSurface + ActionOverflow** 接入 `crud-page` 工具区。
4. **ResourceListBody** 替换 compact 主列表路径；批量 sticky bar。
5. **表单 Overlay** 全屏 Drawer + sticky footer + viewport。
6. **特例页** + 桌面回归 + 验收证据。

## 11. v1 → v2 delta（相对初稿）

- 从「CSS 打补丁」升级为「共享原语 + 可拆分 CRUD」。
- Compact 列表主路径改为**结构化卡片**，CSS block-table 降为 fallback。
- 筛选改为 **Filter Drawer/Sheet**，不是挤在折叠 search 里。
- 工具栏/顶栏统一 **优先级 Overflow**。
- 明确安全区、`dvh`、visualViewport、scroll containment。
- 明确允许重构文件边界与验收条。
