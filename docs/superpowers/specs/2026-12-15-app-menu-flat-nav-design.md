# 应用菜单平铺导航设计

**Status:** Approved for planning (revised after source review)
**Date:** 2026-12-15
**Owner:** Composition / Admin runtime
**Amends:** [ADR-030](../../ADR/030-module-kind-and-app-scope.md) §4（应用根菜单）；
[2026-12-14-module-kind-app-scope-design](./2026-12-14-module-kind-app-scope-design.md) §3.4
**Depends on:** ADR-021, ADR-030（ModuleKind / Hosted / app_key 不变）
**Plan:** [2026-12-15-app-menu-flat-nav.md](../plans/2026-12-15-app-menu-flat-nav.md)

## 1. 问题

W1c 把每个应用做成侧栏一级目录（`forge.app.platform` / `forge.app.mall` / …）。
选应用后，侧栏仍多包一层「应用外壳」，例如「平台管理」下再挂系统/监控/运维。

这把两件不同的事绑在了一起：

| 概念 | 应有职责 |
|---|---|
| **App** | 产品主体与授权作用域（登录选择、会话绑定、菜单/API 过滤） |
| **菜单目录** | 导航分组（系统管理、分销功能组等） |

应用不是导航分组。Hosted（原 Plugin 语义）才是「单独功能、需要自己目录」的单元。

## 2. 目标与非目标

### 2.1 目标

1. 进入某个应用后，侧栏一级项是该应用下的**真实菜单**（页面或 UX 目录），不再出现 `forge.app.*` 外壳。
2. Hosted 模块可贡献**独立顶级目录**（如分销）；归属仍由 owner→host 推导到宿主 `app_key`。
3. 应用作用域、授权表、会话 `app_key`、路由按应用校验保持有效；只改「作用域如何从菜单图推导」。
4. 菜单管理页与侧栏一致：无假根。
5. 手工菜单（`owner_id = None`）与 `forge.host.*` 菜单在平台应用下仍可见（不静默丢失）。
6. 存量库通过 **MenusSeeder 升版本** 触发 sync 删除旧根；关闭 seeds 的部署有明确手工清理说明。

### 2.2 非目标

1. 不改变 ModuleKind / hosts / compose R1–R7。
2. 不引入安装式 plugin 包或 `plugins/` 树。
3. 不在菜单行上新增持久化 `app_key` 列（归属继续从 owner / 祖先推导）。
4. 不重做应用选择页交互；只换 catalog 的 title/icon/home 来源。
5. 不合并或重命名现有 UX 目录 id（`system`、`monitor`、`ops`、`biz.crm` 等）；可调整 `parent_id` / `sort`。
6. 首版不强制「手工顶级菜单必须挂在已有子树」（可 follow-up）；靠 resolve 回退 + 同域校验。

## 3. 决策摘要

**采用方案：去掉应用菜单根；菜单应用归属 = `resolve_menu_app_key`（owner + 祖先回退）。**

- 删除全部 `forge.app.*` `MenuSeed` 根。
- App / Platform 贡献的菜单以真实导航节点为顶级（`parent_id = None`）或挂在 UX 目录下。
- Hosted 菜单允许 `parent_id = None`；R8 按 owner 推导 app_key ∈ 声明宿主。
- `AppCatalog` 的 title / icon / sort / `home_path` 来自 `ApplicationSurface`，不再读菜单根。
- 过滤、同域校验、R8 共用同一套 `resolve_menu_app_key`。

## 4. 应用归属：`resolve_menu_app_key`

### 4.1 Owner → app_key（已有 `app_key_for_owner`）

| owner | 归属 `app_key` |
|---|---|
| `ModuleKind::App` | 该模块 `app_key_for_module` |
| `Platform` / `Internal` | `forge.app.platform` |
| `Hosted` | **第一个**可解析宿主 App 或 Platform 的 `app_key` |
| `forge.host.*` | `forge.app.platform`（前缀规则；不依赖 Module descriptor 表） |

**已知限制（写入 spec）：** Hosted 多宿主时菜单只归属第一个可解析宿主应用；当前 distribution 单宿主不受影响。若未来一插件多宿主菜单，需另案（按 host 分裂菜单或显式 mount）。

### 4.2 菜单行解析（新增，过滤与校验共用）

```text
resolve_menu_app_key(menu, by_id, owner_app_of):
  if menu.owner_id is Some(owner):
    return owner_app_of(owner)   # includes forge.host.* → platform
  # owner_id is None (admin-created menus): walk parents
  walk parent_id chain (cycle → None):
    if ancestor.owner_id is Some(owner):
      return owner_app_of(owner)
  return None   # fail closed → drop from app filter
```

- **不得**给手工菜单写入 `forge.module.*` owner（种子 sync 会把「有 owner 但不在种子集」的行当 stale 删除）。
- 选中会话应用 `A` 时：保留 `resolve_menu_app_key(m) == A` 的行（再过 RBAC）。

### 4.3 Owner map 构建

`AppCatalog`（或并列的解析器）在 boot 时：

1. 对每个 Module descriptor 写入 `owner → app_key_for_owner`。
2. **额外**：`app_key_for_menu_owner("forge.host.*")` 一律走前缀规则 → platform（即使 catalogs 未枚举 host id）。
3. 过滤时对未知 `forge.module.*` owner → None → drop。

## 5. ApplicationSurface（替代菜单根元数据）

### 5.1 形状

类型在 `forge_admin_runtime`：

```rust
pub struct ApplicationSurface {
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub icon: Option<String>,
    pub sort: i32,
    pub home_path: String, // 非空
}
```

`app_key` 由 `app_key_for_module(owner)` 推导，不写入 surface。

### 5.2 Catalog 构建

`AppCatalog::build(descriptors, surfaces: &[(owner_id, ApplicationSurface)])`：

1. 每个已启用 `ModuleKind::App` 必须有对应 surface。
2. `forge.module.system` 已启用时必须有 platform surface → `forge.app.platform`。
3. 缺 surface / 空 `home_path` / 重复 key → fail closed。
4. 不再从菜单根扫描。

`home_path` 权威在 surface。

### 5.3 宿主收集

`wiring/app_surfaces.rs` 显式收集（同 menu fixture 的 cfg 门控）；禁止 `modules.toml` 镜像。

## 6. 校验

| 规则 | 要求 |
|---|---|
| 菜单 id | **禁止** `id.starts_with("forge.app.")`（整段前缀，不只 `is_app_root_id`）；禁止 `business` |
| R8 Hosted | owner 的 `app_key_for_owner` 成功且 ∈ 声明宿主推导集；**允许** `parent_id = None` |
| 父子同域 | 有 parent 的种子：`resolve_menu_app_key(child) == resolve_menu_app_key(parent)`（二者皆须 Some）；否则 boot fail |
| 孤儿 parent / 环 | 仍 fail closed |
| App 元数据 | 每个启用 App + platform 必须有 ApplicationSurface |

`validate_app_menu_roots` → `validate_menu_seed_ids`。  
`validate_hosted_menu_mounts` 不再 `walk_to_root == app_key`。  
新增 `validate_menu_app_domains(seeds, describe)`（或并入同一校验入口）做父子同域。

## 7. 过滤与路由

- `filter_menus_by_app(menus, app_key, catalog)`：用 §4.2 `resolve_menu_app_key`；无解析结果 → drop。
- 路由中间件仍按 resource owner→app_key；与 catalog 对齐测试即可。
- 前端 `toNavTree` 无需剥壳；改写仍以 `forge.app.*` 为一级组的契约测试；bump menu-cache `v3` → `v4`。

## 8. Seed 改挂与顶级顺序

删除：`forge.app.platform` / `forge.app.mall` / `forge.app.cms` / `forge.app.crm`。

| 应用会话 | 侧栏一级（示意） |
|---|---|
| 平台 | `dashboard`、`system`、`system.apps`、`member`、`ops`（含 messaging/assistant/kb 等）、`monitor`、`settings`… |
| 商城 | `biz.mall` + `biz.distribution`（Hosted 顶级目录）等 |
| 内容 / 客户 | `content.cms`；`biz.crm.workbench` + `biz.crm` 目录 |

**平台顶级 sort（显式，避免平铺后冲突）：**

| id | sort | 说明 |
|---|---|---|
| `dashboard` | 0 | 保持 |
| `system` | 20 | 保持 |
| `member` | 22 | 原 20，与 system 冲突；平铺后改为 22 |
| `system.apps` | 25 | 保持 |
| `ops` | 30 | 保持 |
| `monitor` | 40 | 保持 |
| `settings` | 50 | 保持 |
| `profile` / `capabilities` | 90 / 99 | 保持（invisible） |

**挂接决策：** `ops.messaging` / `ops.assistant` / `ops.kb` 从挂 `forge.app.platform` 改为挂 **`ops`**（已有命名与运维分组语义），避免与 `monitor` 抢顶级 sort 40。  
`biz.distribution`：`parent_id = None`。

## 9. 存量与升级

1. **`MenusSeeder` 升到 version 13**，checksum 改为新字面量（如 `v13-flat-app-menus`）；更新 `seed/mod.rs` 版本断言。
2. Seed runner：同 version 改 checksum → `ChecksumChanged` 启动失败；**必须升 version** 才会重跑。
3. Sync（`pg_menus`）会删除不在种子集且带 owner 的 stale 行，并清理 role `menu_ids` 中的对应 id → 默认 `run_seeds=true` 的部署**无需**手工删 `forge.app.*` 根。
4. **`FORGE_RUN_SEEDS=false`** 的部署：须手工删除 `forge.app.*` 菜单行并清理 role `menu_ids`，或临时打开 seeds 跑一次。
5. `forge_user_apps` / 会话 `app_key` 字符串不变。
6. W1c `UPGRADING` 段标为 superseded，指向本节。

## 10. ADR / 文档影响

修订 ADR-030 §4 / R8：

- 删除「每个应用贡献 id=`app_key` 的根菜单」。
- 菜单归属 = `resolve_menu_app_key`；导航顶级 ≠ 应用。
- Hosted 可顶级；推导 app_key 必须是已声明宿主。
- 点明多宿主「第一宿主」限制。

module-kind design §3.4 加 superseded 指针到本文。

## 11. 验收

1. 平台侧栏无「平台管理」外壳；一级为工作台 / 身份与权限 / …；member 排在 system 之后。
2. 商城侧栏无「商城」外壳；分销为独立一级目录。
3. 菜单管理树无 `forge.app.*`；挂在 `system` 下的手工菜单（owner 空）在平台会话仍可见。
4. `--features mcp-http`（及 agent-run）时 `ops.mcp` / runs 菜单出现在平台应用。
5. 应用选择 title/icon/`home_path` 正确。
6. 升 seeder v13 后存量库可启动；同版只改 checksum 的负例仍 fail closed（既有 runner 行为）。
7. `check-standards.ps1`；`cargo test`（system / mall / cms / crm / distribution / settings / admin-server）；前端 menu-runtime + menu-cache；`check-admin-frontends.mjs`。

## 12. 实现波次

| Wave | 内容 |
|---|---|
| W0 | Surface 类型；`resolve_menu_app_key` + Catalog/filter/校验签名；**一次清扫全部调用点与同 crate 测试**；MenusSeeder v13 |
| W1 | 各模块删根、改挂、sort；distribution 顶级；messaging/assistant → ops；settings_surface 等断言 |
| W2 | 前端测试改写 + cache v4；ADR / UPGRADING；验收 |

中间态允许在 W0 完成前编译红；W0 结束必须绿。不引入第二套菜单缓存；不手改生成模块表。
