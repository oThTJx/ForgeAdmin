# Module kind 目录布局与命名约束

**Status:** Implemented（2026-12-16）  
**Date:** 2026-12-16  
**Owner:** Composition / repo layout  
**Amends:** [`docs/STANDARDS.md`](../../STANDARDS.md) §1 / 模块清单路径；[`crates/modules/README.md`](../../../crates/modules/README.md)；[`AGENTS.md`](../../../AGENTS.md)；[`docs/MIGRATIONS.md`](../../MIGRATIONS.md) baseline lock 路径迁移句  
**Clarifies / partially supersedes:** [2026-12-14-module-kind-app-scope-design.md](2026-12-14-module-kind-app-scope-design.md) §2.2 非目标「不把 `crates/modules/` 拆成目录」——该条禁止的是 `applications/` / `plugins/` **第二套包树**；本设计允许与 `ModuleKind` **同名** 的导航子目录（旧 spec 已加 superseded 指针）  
**Does not amend:** ADR-021 五名词；ADR-030 `ModuleKind` 语义与 R1–R8；Cargo 包名 `forge-module-*`；Module id `forge.module.*`  
**Depends on:** ADR-030、`export-module-catalog`、`scripts/check-dep-edges.ps1`、根 `modules.toml`、`scripts/migrations.lock.json`

---

## 0. Review amendments（2026-12-16）

| # | 问题 | 处理 |
|---|------|------|
| B1 | `migrations.lock.json` 以相对路径为 key；`git mv` 后 CI 红 | 搬迁后 `--update-lock`；只允许 key 变、hash 不变；`MIGRATIONS.md` 注明纯路径迁移 |
| B2 | `check-modules.mjs` 写死 `crates/modules/${crate}` | 按 workspace members 匹配 `crates/modules/*/${crate}` |
| B3 | `check-canonical-architecture` / ai 扫描路径 fail-open | 递归或 metadata 解析；找不到 manifest = violation；更新 walk 根路径 |
| I4 | L1–L5 丢失「只能有已知 crate」 | 新增 **L6** |
| I5 | 删 `$allowed` 会使 standards §10 静默 no-op | 删除 §10（由 L4 覆盖）；`.sh` 对等段显式改写 |
| I6 | layout 门禁用 Node，非 PowerShell | `scripts/check-module-layout.mjs`；与 modules/migrations 门禁同构 |
| I8 | Task2 单独 commit 不可构建 | 搬迁 + workspace 路径改写 **同一 commit** |
| I10 | L1 强制四 kind 目录永远存在 | 改为：存在的段必须合法；不要求全集 |

---

## 1. 目标与非目标

### 1.1 目标

1. **人眼导航**：打开 `crates/modules/` 能立刻按 Platform / App / Hosted / Internal 找到模块。
2. **标准约束**：路径 kind 与 `ModuleDescriptor.module_kind` 必须一致，CI 失败关闭。
3. **命名清晰且稳定**：包名 / id 继续表达「一等 Module + 域名」；角色从路径与 descriptor 读取，不从包名前缀编码。
4. **一次搬迁可维护**：workspace members、path deps、硬编码脚本路径全部切到新路径；门禁防止回潮扁平布局。

### 1.2 非目标

- 按 kind 重命名 Cargo 包（禁止 `forge-app-*` / `forge-hosted-*` / `forge-platform-*`）。
- 新建 `plugins/`、`applications/`、`extensions/`、`capabilities/` 树（ADR-021 / STANDARDS 禁边不变）。
- 把 kind 写入 `modules.toml` 作为第二权威（kind 只以 descriptor → catalog 为准）。
- 改动 `crates/{kernel,contracts,runtime,adapters,compose,tools,umbrella,testing}` 命名或分层。
- 改动 `apps/forge-admin/web/src/modules`（产品 UI 页，不是 Forge Module）。
- 改变任何模块的 `ModuleKind` 赋值（本次只搬家 + 门禁；`crm` 仍为 App）。
- 修改 compose / Hosted 激活语义（R1–R8 已由 ADR-030 覆盖）。

---

## 2. 决策摘要

| 决策 | 选择 | 理由 |
|------|------|------|
| 布局 | `crates/modules/<kind>/forge-module-*` | kind 已是产品词汇；目录只是投影，不是新名词 |
| 包名 / 叶子目录名 | 仍 `forge-module-<name>`，且二者相等 | `cargo -p`、STANDARDS、现有依赖图零改语义 |
| Module id | 仍 `forge.module.<name>` | 运行时与 Bundle 引用稳定 |
| `-api` 合同 crate | 与 owner **同 kind 目录** | 合同从属于实现模块，不是第四类 Module |
| kind 字符串权威 | `ModuleDescriptor.module_kind`（经 `export-module-catalog`） | crate/api **名**仍来自 `modules.toml`；路径是 kind 的强制镜像，不在 toml 再写 kind |
| 包名编码 kind | **禁止** | kind 可变；编码进包名会复活双世界观并制造 rename 风暴 |
| 其它 crates / apps | **不改** | 已有清晰分层；问题集中在 modules 扁平堆 |

这与 ADR-030「`ModuleKind` 是从属元数据、不是第六名词」一致：目录段是**导航与门禁投影**，不是独立组合单位。

---

## 3. 目标树

```text
crates/modules/
  README.md
  platform/
    forge-module-system/
    forge-module-system-api/
    forge-module-settings/
    forge-module-task/
    forge-module-storage/
    forge-module-messaging/
    forge-module-messaging-api/
    forge-module-integrations/
    forge-module-integrations-api/
    forge-module-payment/
    forge-module-payment-api/
    forge-module-ai/
    forge-module-ai-api/
    forge-module-assistant/
    forge-module-member/
  app/
    forge-module-mall/
    forge-module-mall-api/
    forge-module-cms/
    forge-module-crm/
  hosted/
    forge-module-distribution/
    forge-module-distribution-api/
  internal/
    forge-module-health/
    forge-module-worker/
    forge-module-case-analysis/
```

### 3.1 目录段枚举（小写，与 catalog 序列化一致）

| 路径段 | `ModuleKind` | 用途 |
|--------|--------------|------|
| `platform` | `Platform` | 跨切基础设施；Admin 面属内建平台应用 |
| `app` | `App` | 可独立启用的产品主体 |
| `hosted` | `Hosted` | 必须挂宿主；仍是一等 Module |
| `internal` | `Internal` | 样板/进程角色/可选 tracer；不进应用目录 |

禁止其它段名（含 `plugin`、`plugins`、`application`、`applications`、`sample`、`core`）。

### 3.2 当前清单映射（搬迁时冻结；以 catalog 为准）

| Crate | Kind 目录 |
|-------|-----------|
| `forge-module-system` (+ `-api`) | `platform` |
| `forge-module-settings` | `platform` |
| `forge-module-task` | `platform` |
| `forge-module-storage` | `platform` |
| `forge-module-messaging` (+ `-api`) | `platform` |
| `forge-module-integrations` (+ `-api`) | `platform` |
| `forge-module-payment` (+ `-api`) | `platform` |
| `forge-module-ai` (+ `-api`) | `platform` |
| `forge-module-assistant` | `platform` |
| `forge-module-member` | `platform` |
| `forge-module-mall` (+ `-api`) | `app` |
| `forge-module-cms` | `app` |
| `forge-module-crm` | `app` |
| `forge-module-distribution` (+ `-api`) | `hosted` |
| `forge-module-health` | `internal` |
| `forge-module-worker` | `internal` |
| `forge-module-case-analysis` | `internal` |

纯 `-api` crate 没有 `Module` descriptor：门禁规则是「与同名前缀的 impl crate 同目录」；若尚无 impl（不应发生），则失败。

---

## 4. 命名标准（写入 STANDARDS）

替换现有「`crates/modules/forge-module-*`」句为：

1. **路径**：`crates/modules/<kind>/forge-module-<name>/`，其中 `<kind> ∈ {platform, app, hosted, internal}`，且必须等于该 Module 的 `module_kind`（小写）。
2. **Cargo 包名** = **叶子目录名** = `forge-module-<name>`。
3. **Module id** = `forge.module.<name>`（点分；与历史一致）。
4. **合同 crate**：`forge-module-<name>-api`，路径与 `forge-module-<name>` 同 `<kind>` 目录。
5. **禁止**：
   - 在 `crates/modules/` 根下直接放置 `forge-module-*`（扁平回潮）。
   - 包名 / 目录使用 `forge-app-*`、`forge-hosted-*`、`forge-platform-*`、`forge-plugin-*`、`forge-extension-*`。
   - 为 kind 另建 `plugins/` / `applications/` 包树。

`modules.toml` 的 `crate` 字段仍只写 Cargo 包名（不含路径）；路径由 workspace / `[workspace.dependencies]` 的 `path` 表达。

---

## 5. 门禁设计

### 5.1 新检查：`scripts/check-module-layout.mjs`（Node）

由 `scripts/check-standards.ps1` / `.sh` 调用（`scripts/ci.sh` 已跑 standards，**不必**再直调一遍）；**失败关闭**。实现选 Node（与 `check-modules.mjs` / `check-migrations.mjs` 同构），避免 `pwsh` 在仅有 Windows PowerShell 的 agent 上静默缺失，也避免嵌套 `Set-Location` 污染父进程。

输入：

- `cargo run -p forge-admin-server --bin export-module-catalog --all-features` 的 JSON（`module_kind` = `ModuleKind::as_str()`：`platform|app|hosted|internal`）。
- 根 `modules.toml`（crate / api 名，**不含** kind）。
- 根 `Cargo.toml` workspace `members`（或 `cargo metadata` manifest paths）。
- 磁盘：`crates/modules/<kind>/<crate>/`。

规则（任一失败即非零退出）：

| ID | 规则 |
|----|------|
| L1 | `crates/modules/` 根下**仅允许** `README.md` 与合法 kind 目录名（`platform`/`app`/`hosted`/`internal`）。禁止根级 `forge-module-*` 或其它子目录。**不要求**四个 kind 目录全部存在（空 kind 可省略，无需 `.gitkeep`）。 |
| L2 | 每个 catalog 中的 module crate：磁盘 / member 路径必须为 `crates/modules/<kind_lower>/<crate>`，`kind_lower` 与行内 `module_kind` 一致。 |
| L3 | 每个 `forge-module-*-api` 目录：存在对应 impl（去 `-api`）；二者同一 kind 目录。 |
| L4 | kind 目录下每个 crate 目录名必须以 `forge-module-` 开头，且等于 `[package].name`。 |
| L5 | 在 `crates/modules/` 下禁止目录名 / 包名匹配 `^forge-(app\|hosted\|platform\|plugin\|extension)-`。 |
| L6 | kind 目录下每个 `forge-module-*` **impl**（非 `-api`）必须出现在 catalog∩`modules.toml`；每个 `*-api` 必须等于某 module 的 `api` 字段。接回旧 `$allowed` 白名单职责。 |

`-SelfTest` / fixture 模式不编译 host；live 模式才跑 `export-module-catalog`。

### 5.2 既有门禁（必须随搬迁改路径或解析方式；禁止 fail-open）

| 脚本 | 动作 |
|------|------|
| `check-dep-edges.ps1` | **保留**（manifest 已用 `(^\|/)crates/modules/`，嵌套仍成立）。CI 中 **先于** layout live 检查跑，复用 target 缓存。 |
| `check-modules.mjs` | `crateMemberPath` 改为在 workspace members 中匹配 `crates/modules/*/${crateName}`（唯一命中）；仍不向 `modules.toml` 写 kind。 |
| `check-canonical-architecture.(ps1\|sh)` | 按目录名递归找 `**/forge-module-X/Cargo.toml`；**找不到 = violation**（不再 `if Test-Path` 跳过）。 |
| `check-standards.ps1` / `.sh` | 调用 layout `.mjs`；更新 required paths / Cargo needles；**删除**依赖 `$allowed` 的 §10（L4 覆盖）；§6 core→crm 扫描改为递归/metadata 找 manifest。 |
| `check-admin-frontends.mjs` / `check-strip-matrix.ps1` / `ai-gates.yml` | 更新为 kind 嵌套路径。 |
| `check-ai-cutover.mjs` / `check-agent-runtime-boundaries.mjs` | 更新 `SCAN_ROOTS` / `scanRoots`；根路径缺失视为 violation（不得空 walk 静默通过）。 |
| `check-migrations.mjs` + `migrations.lock.json` | 搬迁后 `--update-lock`；review：**仅 key 路径变、hash 全不变**。 |
| `check-modules.fixtures/**` | fixture workspace member 路径改为嵌套（或按包名匹配后与生产同逻辑）。 |

### 5.3 权威关系

```text
Module::descriptor.module_kind  →  export-module-catalog
modules.toml (crate/api names only)
                                      ↓
                         check-module-layout.mjs (L1–L6 path mirror)
Cargo.toml members / path deps       ←  人维护；L2/L6 捕获漂移
```

不在 `modules.toml` 增加 `kind` 字段。

---

## 6. 文档与生成面

对活文档执行全仓 grep `crates/modules/forge-module-`，逐条更新规范性位置（带日期的评审记录 / 历史 plans 不改）：

| 面 | 动作 |
|----|------|
| `docs/STANDARDS.md` | §1 表与命名 + 文中其它扁平路径（含模块清单步骤约 L326） |
| `AGENTS.md` / `.cursor/rules/forge-standards.mdc` | 同步 `crates/modules/<kind>/forge-module-*` |
| `crates/modules/README.md` | **更新**已有 Path 列值为嵌套路径；措辞改为「kind 目录是导航/门禁投影，不是第二套包树」 |
| `docs/MODULE-AUTHORING.md` / `ARCHITECTURE.md` / `FRONTENDS.md` / `DOMAIN-STRUCTURE.md` / `ROADMAP.md` | 脚手架与地图路径 |
| `docs/MIGRATIONS.md` | 注明：纯路径迁移允许 `check-migrations.mjs --update-lock` 刷新 lock **keys**；SQL 内容变更仍须新版本号（ADR-033 freeze 不变） |
| `scripts/ai-authoring/WIRING-CHECKLIST.md` + `scenarios/*.md` | 活作者指南路径 |
| `docs/ADR/030` | **不改** |
| 历史 plans/specs / `docs/security/*REVIEW*` | 不批量改 |

---

## 7. 搬迁与验证（实现时展开为 plan）

1. 落地 `check-module-layout.mjs`（L1–L6）+ fixtures（可先于搬迁绿）。
2. `git mv` + 更新根 `Cargo.toml` members / workspace deps —— **同一可构建 commit**。
3. 更新 §5.2 全部路径消费者（含 `migrations.lock.json` refresh）；layout 接入 standards/ci。
4. 更新 §6 文档面。
5. 验证：`cargo metadata`、`check-migrations`、`check-modules`、`check-module-layout`、`check-standards`、`check-dep-edges`（先于 layout live）、`check-canonical-architecture`、ai 边界脚本、`cargo check -p forge-admin-server`。

回滚：搬迁+workspace 路径为一个 revert 单元；门禁/文档可短 stack。

---

## 8. 对其它目录的评审结论

| 区域 | 结论 |
|------|------|
| `crates/kernel` … `testing` | 分层正确；包名 `forge-*` 合理；**本次不动** |
| `crates/runtime/forge-admin-runtime`、`apps/forge-admin/server` | `admin` 表示产品宿主/能力运行时，不是 Module；**保持** |
| `bundles/*.bundle.toml` | 数据面，按产品切片；**保持扁平** |
| `apps/{api-minimal,worker}` | 仅 profile；**保持** |
| `apps/forge-admin/web/src/modules` | 前端页面域；与 Forge Module 同词不同物；**不改名、不按 ModuleKind 拆** |

唯一值得在 STANDARDS 里加一句澄清的是：前端 `src/modules` ≠ `crates/modules`（已有分层文档则引用即可，避免重复）。

---

## 9. 风险与缓解

| 风险 | 缓解 |
|------|------|
| 大量硬编码旧路径漏改 | 全仓 grep + L1 禁止根级 crate；CI 必跑 |
| 被理解成「Hosted = plugin 包」 | 文档明确：仍是 `forge-module-*`，kind 目录仅四枚举值 |
| kind 变更需挪目录 | 正确且少见；门禁强制同步，避免静默不一致 |
| workspace glob 诱惑 | **不用** `crates/modules/*/*` 隐式 members（若采用须另议）；本设计保持显式 members，与「registry 显式」一致 |

---

## 10. 成功标准

- `crates/modules/` 根下无 `forge-module-*` 目录。
- L1–L6 绿；未知 `forge-module-foo` 不能仅因包名合法而通过。
- `migrations.lock.json` keys 为嵌套路径且 hash 与搬迁前一致。
- `check-modules` / `check-canonical-architecture` / ai 扫描门禁在新路径上 fail-closed 绿。
- `cargo check -p forge-admin-server` 通过；`check-dep-edges` 仍绿。
- 活文档无误导性扁平模块路径；无 `forge-app-*` / `forge-hosted-*` 包名。
