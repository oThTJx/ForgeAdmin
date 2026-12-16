# Admin 前端设计健康度基线

- 日期：2026-12-10
- 分支：`refactor/admin-frontend`
- 对象：`apps/forge-admin/web`
- 方法：`dual-source (A: design-audit 子代理 · B: detect.mjs CLI)`；浏览器叠加层未跑——无运行中的 dev 栈
- 可复跑：`apps/forge-admin/web/tests/design/design-health-baseline.test.ts`

## 一、评分

| # | 启发式 | 分 | 依据（可机器验证） |
|---|---|---|---|
| 1 | 系统状态可见性 | 2 | 34 个页面文件不引用 `AdminPage`/`AdminState` |
| 2 | 系统与真实世界匹配 | 3 | 面向运维的标签；个别内部术语外泄 |
| 3 | 用户控制与自由 | 3 | 有取消/关闭，但 `refreshTab` 清空全站缓存违反直觉 |
| 4 | 一致性与标准 | 1 | 见下方量化指标 |
| 5 | 错误预防 | 3 | 破坏性操作有确认、有乐观锁 |
| 6 | 识别优于回忆 | 3 | 行操作带文字、命令面板、面包屑 |
| 7 | 灵活性与效率 | 3 | 快捷键、批量、列表视图、悬停预热 |
| 8 | 美学与极简 | 2 | 41 处裸 `font-size`；`font-weight:650` 28 处 |
| 9 | 错误恢复 | 2 | 错误态存在但措辞不统一 |
| 10 | 帮助与文档 | 2 | 应用内缺上下文帮助 |
| **合计** | | **24/40** | Acceptable（20–27） |

认知负荷：8 项清单失败 3 项（最简选项 / 视觉层级 / 渐进披露）→ 中等。

## 二、量化指标（ratchet 基线）

统计口径：**每条 CSS 声明计一次**，范围 `src/styles/*.css` 排除 `tokens.css`（后者是数值真源，不算违规）。下表与 `2026-12-10-frontend-design-baseline.json`（D9 门禁生成）逐项一致。

| 指标 | 门禁基线 | 目标 | 责任任务 |
|---|---|---|---|
| 裸 spacing 声明（`padding`/`margin`/`gap`） | **211** | 0 | D4 |
| 其中非 4px 网格值 | **79** | 0 | D4 |
| 裸 `font-size` 声明 | **41** | 0 | D5 |
| 裸 `font-weight` 声明 | **69** | 0 | D5 |
| 裸 `border-radius` 声明 | **9** | 0 | D1/D4 |
| `tokens.css` 之外的色值字面量 | **5**（审计时 13，D2 已清 8） | 0 | D2 |
| `var(--ant-*)` 使用（非标准 Ant 变量名） | **0**（审计时 4） | 0 | D2 |
| 焦点环实现数 | **1**（审计时 6） | 1 | D3 |
| 对 `width`/`height`/`padding`/`margin` 的 transition | **2** | 0 | D12 |
| 不引用 `AdminPage`/`AdminState` 的页面组件 | **34** | 0 | D6 |
| 单文件出现 ≥2 个 `type="primary"` | **12** | 0 | D7 |

门禁：`node scripts/check-design-tokens.mjs`（warn 模式，只禁止上升）。D10 把目标列全部压到 0 后转为 error。

最差文件（裸 spacing 声明数）：`shell.css` 40、`dashboard.css` 37、`ai.css` 27、`integrations.css` 19、`storage-policy.css` 14、`skeleton.css` 11。

> 口径说明：审查子代理按"值"统计得到 spacing 256 / font-size 22 / radius 7；本表按"声明"统计得到 211 / 41 / 9。两者不矛盾——同一行 `padding: 8px 12px` 按值计 2 次、按声明计 1 次。**以本表为准**，因为测试就是按这个口径断言的。定性结论不变：`shell.css` 与 `dashboard.css` 是最差的两个文件。

## 三、设计契约的四处矛盾（D1 处理）

| 维度 | DESIGN.md | tokens.css | main.tsx theme |
|---|---|---|---|
| Radius | 3 / 5 / 8 / 12 / pill | `-sm:5` | `borderRadius:4`（4 不在刻度内） |
| Control height | 24 / 32 / 40 | `-h-lg:38` | `compact?28:32`、`compact?36:40` |
| Page padding | 18–28 | `-padding:18px` | `Card.paddingLG:18` |
| Type | 12/13/14/16/20/24 | 另多一级 `--fa-font-display:2.75rem` | — |

## 四、明确不改的部分

`DIALOG_WIDTHS` 的 8 个语义化宽度；暗色单点真源架构（20 个 CSS 文件里 `[data-theme="dark"]` 出现 0 次）；`1px solid var(--fa-border)` 边框体系；表格骨架与真实行同高；表格密度 40/44/13/12；`admin-page.css` 的 100% token 采用（修复目标样板）；按钮基线克制（235 个 Button 中 primary 仅 48）；平台字体栈（零 webfont 请求）。

## 五、已知限制

- 没有浏览器截图与叠加层：本基线的证据全部来自源码与构建产物，视觉细节需在 D4/D6 的人工走查中补验。
- 对比度与触达尺寸未测，留给 D11。