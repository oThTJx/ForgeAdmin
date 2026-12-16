> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# C 端消息中心 + 收件人身份维度 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` when it is in this session's skill catalog (advanced bundle); otherwise use `executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 给消息系统加上收件人身份维度，交付 C 端消息中心，并把 C 端路由收敛到一个默认安全的已认证路由类。

**Architecture:** 沿用 OUT 已建的收件箱/投递/幂等机制，只把 `recipient_kind` 并入它们的键；C 端读取面与 `member_routes` 贡献族是本计划新增的部分。投递真相一律在**读取时**由 delivery 聚合，绝不落存储字段。偏好（`messaging_preferences`）是本计划新增表，与 OUT 的 optout 并存、不合并。

**Tech Stack:** Rust / Axum / sqlx-postgres / `forge-module-messaging{,-api}` / `forge-auth` / `forge-assembly` / `forge-web-axum` / React + TanStack Query + Ant Design。

**Spec:** `docs/superpowers/specs/2026-12-10-cend-message-center-design.md`

**Plan revision:** 2026-12-11（对照仓库事实与 writing-plans 自检后，**与 design 第三版同步修订**；未改代码。）

---

## 审查结论（2026-12-11）

对旧 design + 旧计划评估后判定二者均不可按原文执行。下列问题已在 **design 第三版** 与 **本计划** 中一并改正。

| 严重度 | 问题 | 处置（design + plan） |
|---|---|---|
| **阻断** | 模块片段假设从 **v9/v10** 起；仓库已占用 1–10，且 `SCHEMA_SQL_V9` 已是 SMS mapping | 改为 **v11 / v12 / v13**；常量名不得复用 `SCHEMA_SQL_V9` |
| **阻断** | 前端路径写 `src/admin/*` | 改为 `src/modules/ops/messaging/`、`src/core/*`、`src/layout/NotificationBell.tsx` |
| **阻断** | 宿主迁移假设 max=24、测试名含 `rbac_v2` | 以 **28** 为基准；测试名 `host_ledger_is_append_only_and_ends_with_job_run_history` |
| **高** | preferences 表 / 决策序在旧计划无 Task | design §5.1.5 + plan Task 1b / Task 5 |
| **高** | Spec §7#11 并发双发无 Task | plan Task 1 |
| **高** | `toNavTree(tree, { badgeOf })` 与现签名不符 | design §5.5 + plan Task 7：可选 overlay，兼容现签名 |
| **中** | inbox 裸谓词「9 处」过时 | 门禁改为 grep **0 命中**（现约 10 处） |
| **中** | OUT checkbox 与树内表状态不一致 | 硬前置改为**表形状存在性断言** |
| **中** | 「迁 5 路由」与 4 条列表矛盾 | 统一为 **4** 条 |
| **中** | 计划步骤过薄 | 补接口 / 命令 / 断言 |
| **低** | `npm test` | `pnpm --filter forge-admin-web test` |
| **低** | 行为破坏无 CHANGELOG | Task 4 / Task 6 |

**仍有效的设计决策：** 读取时计算 progress；不落 `outcome`；不读 cookie；messaging↔member 双向禁边；确定性 inbox id 并入 kind；三族路径归一化互斥；`test_only` 传播；preference 与 optout 分表。

---

## 硬前置

**OUT 相关表与机制必须已存在于当前树。** 执行前先确认（不要只看 OUT 计划 checkbox）：

```powershell
Select-String -Path crates\modules\forge-module-messaging\src\lib.rs -Pattern 'MigrationFragment::new'
Select-String -Path apps\forge-admin\server\src\database\migrations.rs -Pattern 'Migration::new\('
psql "$env:FORGE_DATABASE_URL" -c "\d messaging_campaign_recipients" -c "\d messaging_optouts" -c "\d messaging_deliveries" -c "\d messaging_idempotency"
```

写作时（2026-12-11）仓库事实：

- 模块片段已到 **10**（含 `SCHEMA_SQL_V9` SMS mapping、`schema_sql_v10` templates-bootstrap）→ 本计划新片段从 **11** 起。
- 宿主迁移已到 **28**（`jobs-schedule-rebaseline-marker`）→ 新宿主迁移 = 执行时 max + 1（预期 **29**）。
- `messaging_campaign_recipients` PK 仍为 `(campaign_id, user_id)`（尚无 `recipient_kind`）。

若三张核心表或幂等表不存在 → **停止**，先完成 OUT 剩余落地，再回来。

---

## Global Constraints

- 模块迁移片段：**v11**（campaigns/recipients/deliveries kind）、**v12**（optouts kind）、**v13**（`messaging_preferences`）。不得复用 1–10，不得复用常量名 `SCHEMA_SQL_V9` / `schema_sql_v10`。SQL 正文与 design §5.1.1 / §5.1.2 / §5.1.3 / §5.1.5 一致。
- 宿主迁移版本 = 执行时 `migrations.rs` 最大值 + 1。同 commit 更新 append-only 测试：冻结 **23–28**（及当时已有的全部既有条目）文本不变，断言新迁移在末尾；**不要**再假设测试名含 `rbac_v2`。
- `forge_notifications` 6 号迁移文本冻结，只增列/索引。
- `check-dep-edges.ps1` 双向禁止 `messaging` ↔ `member`：会员地址解析必须在**宿主**实现。
- 每个新权限码必须有 `button_seed`（`menu_coverage`），否则 CI 红。本计划新增：`messaging.delivery.pii`、`messaging.preference.manage`；菜单：`ops.messaging.suppressions`。
- 会员路由只接受 `Authorization: Bearer`，**不读** `forge_session` cookie。
- 前端只改 `apps/forge-admin/web` 的 `src/{modules,core,layout,runtime}`；禁止新建 `src/admin`。
- 既有测试必须持续通过：`campaign_flow`、`channel_delivery`、`consent`、`inbox_ops`、`routes_http`、`realtime_auth`，以及 OUT 已落地的套件。

## Review Focus

| # | 输入 / 条件 | 合理预期 |
|---|---|---|
| 1 | 运营用户与会员使用同一 id 字符串 | 六个入口（page/unread_counts/mark_read/mark_all_read/delete/clear_read）全部互不可见 |
| 2 | delivery 仍为 `pending` 时查看 campaign | 显示 `in_flight`，**绝不**显示 `accepted` |
| 3 | 路径参数同名不同名（`/a/{x}` vs `/a/{y}`）跨两族 | 启动失败，不是运行时 panic |
| 4 | `test_only` 会员登录后读消息 | 只能读 `system`/`security`；其地址解析返回 `None` |
| 5 | 带 `pii` 权限与不带权限分别导出投递 | 前者明文，后者 `address` 与 `error` 均掩码且表头声明脱敏列 |
| 6 | `announce` + `in_app` preference=deny | 不再产生该会员的收件箱行（optout 仍只拦 marketing） |
| 7 | 两实例 + PG store 同 key 双发 | 只形成一个 campaign / 一条幂等主体 |

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| OUT 表缺失或形状不符 | High | 硬前置 + Task 1 Step 1 形状断言；不存在则停 |
| 误复用 `SCHEMA_SQL_V9` 常量名覆盖 SMS mapping | High | 新常量 `SCHEMA_SQL_V11`/`V12`/`V13`；Step 1 grep 确认 9/10 仍指向原片段 |
| 换主键在非空表上锁表 | Med | 执行前 `count(*)`；大表走「加列 + 新建唯一索引 + 三步切换」 |
| `ModuleContributions` 加字段波及全仓编译 | Med | Task 3 Step 1 先跑全量基线 |
| 归一化互斥误伤既有路由 | Med | 先只收集不报错，确认既有 public∩protected 无冲突再启用三族 |
| `toNavTree` 签名改坏菜单 | Med | 只加可选参数；`menu-context` / vitest 覆盖 badge 注入 |
| 执行时 fragment/宿主 max 又前进 | Med | Task 1 Step 1 重读 `lib.rs` / `migrations.rs`，按 max+1 顺延并改本计划内编号 |

## Open Questions（执行期可定，不阻塞开工）

- C 端分页默认 20 / 最大 100（design §10）。
- 掩码形态（`a***@b.com` vs `***@b.com`）。
- `useUnreadCount` 的 `refetchInterval`（30s 起步）。
- 会员路由 rate limit 分档数值。

---

## File Structure

| 文件 | 责任 |
|---|---|
| `crates/modules/forge-module-messaging-api/src/lib.rs` | `RecipientKind` / `Recipient` / `notify_recipient`；偏好类型 |
| `crates/modules/forge-module-messaging/src/campaign.rs` | `SCHEMA_SQL_V11`；targets/deliveries 的 kind 维度 |
| `crates/modules/forge-module-messaging/src/unsubscribe.rs` 或新建 `preferences.rs` | `SCHEMA_SQL_V12`（optouts）、`SCHEMA_SQL_V13`（preferences）+ store |
| `crates/modules/forge-module-messaging/src/inbox.rs` | `Recipient` 化 + `seq` 游标；WHERE 双谓词 |
| `crates/modules/forge-module-messaging/src/member_routes.rs` | **新建**：C 端消息 + 偏好路由 |
| `crates/modules/forge-module-messaging/src/routes.rs` | 运营侧 `after_seq`、进度视图、脱敏 |
| `crates/modules/forge-module-messaging/src/channels.rs` | 日志地址掩码（若 OUT 未掩码则补；已掩码则只回归） |
| `crates/runtime/forge-auth/src/member.rs` | **新建**：`MemberPrincipal` / resolver / 中间件 |
| `crates/adapters/forge-web-axum/src/contribution.rs` | `MemberRouterContribution` |
| `crates/compose/forge-assembly/src/contributions.rs` | 第 14 字段 + `merge` + 归一化互斥 |
| `crates/modules/forge-module-member/src/auth.rs` | 实现 resolver；**4** 条路由迁入 `member_routes` |
| `apps/forge-admin/server/src/database/migrations.rs` | 宿主 `forge_notifications` 增列；append-only 断言 |
| `apps/forge-admin/server/src/wiring/route_mount.rs` | 挂 `member_routes` + 独立 rate limit |
| `apps/forge-admin/server/src/http/realtime.rs` | `Lagged` → `realtime.gap` |
| `apps/forge-admin/server/src/host.rs` | `MemberRecipientDirectory`、`KindDispatchDirectory` |
| `apps/forge-admin/server/src/minimal.rs` | 同步 slot 装配 |
| `docs/ADR/029-member-authenticated-route-class.md` | **新建** |
| `apps/forge-admin/web/src/modules/ops/messaging/**` | 控制台（campaigns/deliveries/inbox + SuppressionsPage） |
| `apps/forge-admin/web/src/core/query/keys.ts` | `messaging.unreadCount()` |
| `apps/forge-admin/web/src/core/menu/runtime.ts` | `toNavTree` 可选 badge overlay（保持纯函数） |
| `apps/forge-admin/web/src/layout/NotificationBell.tsx` | gap 帧 → `after_seq` 补齐 |
| `apps/forge-admin/web/src/runtime/menu-context.tsx` | 注入 unread badge |
| `CHANGELOG.md` | logout 行为变更、投递地址默认脱敏 |

---

# Phase A — 身份维度与游标

### Task 1: 收件人身份维度贯穿

**Files:**
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`
- Modify: `crates/modules/forge-module-messaging/src/campaign.rs`、`inbox.rs`、`lib.rs`、`unsubscribe.rs`（optout 谓词）
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Test: `crates/modules/forge-module-messaging/tests/inbox_ops.rs`、新建 `tests/recipient_kind.rs`、`tests/recipient_kind_pg.rs`

**Interfaces:**
- Consumes: 已存在的 `messaging_campaign_recipients`、`messaging_optouts`、`messaging_deliveries`、幂等 store
- Produces:
  - `messaging_api::RecipientKind { Operator, Member }`、`Recipient { kind, id }`
  - `InboxStore::{create,page,list_since,unread_counts,mark_read,mark_unread,mark_all_read,delete,clear_read}(…, &Recipient, …)`
  - `InboxRecord.recipient_kind: String`
  - `campaign::SCHEMA_SQL_V11`（= design §5.1.1 SQL）
  - `SCHEMA_SQL_V12`（= design §5.1.2 SQL，挂在 unsubscribe/optouts 侧）
  - `delivery_scope_key(kind: RecipientKind, campaign_id: &str, recipient_id: &str) -> String`
  - inbox 确定性 id：`sha256("campaign\0{kind}\0{campaign_id}\0{recipient_id}")`

- [ ] **Step 1: 确认前置与片段号**

```powershell
Select-String -Path crates\modules\forge-module-messaging\src\lib.rs -Pattern 'MigrationFragment::new'
psql "$env:FORGE_DATABASE_URL" -c "\d messaging_campaign_recipients" -c "\d messaging_optouts" -c "\d messaging_deliveries"
```
Expected: 最大 fragment ≥ 10；三张表存在；`messaging_campaign_recipients` PK 为 `(campaign_id, user_id)`。**表不存在则停止。** 若 max 已 >10，新片段取 max+1 起，并改本 Task 内所有 v11/v12 编号。

- [ ] **Step 2: 写失败的测试**

`tests/recipient_kind.rs`：
```rust
#[tokio::test]
async fn same_id_string_is_isolated_across_the_six_entry_points() {
    let store = MemoryInboxStore::new();
    let op = Recipient { kind: RecipientKind::Operator, id: "shared".into() };
    let mb = Recipient { kind: RecipientKind::Member,   id: "shared".into() };
    let row = store.create(InboxRecord::new(&op, "t", "b", 1)).await.unwrap();
    assert_eq!(store.page(&mb, InboxFilter::page(0, 10)).await.unwrap().1, 0);
    assert!(store.unread_counts(&mb).await.unwrap().iter().all(|c| c.unread == 0));
    assert_eq!(store.mark_read(&mb, &[row.id.clone()], 2).await.unwrap(), 0);
    assert_eq!(store.mark_all_read(&mb, 3).await.unwrap(), 0);
    assert_eq!(store.delete(&mb, &[row.id.clone()]).await.unwrap(), 0);
    assert_eq!(store.clear_read(&mb).await.unwrap(), 0);
}

#[test]
fn delivery_scope_key_includes_recipient_kind() {
    assert_ne!(
        delivery_scope_key(RecipientKind::Operator, "c1", "shared"),
        delivery_scope_key(RecipientKind::Member,   "c1", "shared"),
    );
}
```

`tests/recipient_kind_pg.rs`（无 `FORGE_DATABASE_URL` 时跳过）：
```rust
#[tokio::test]
async fn migration_adds_recipient_kind_and_rebuilds_keys();
#[tokio::test]
async fn v11_v12_are_idempotent_on_rerun();
#[tokio::test]
async fn concurrent_notify_with_pg_store_collapses_to_one_subject();
// tokio::join! 两个 MessagingService + Pg store，同 idempotency key → 一个主体
// 禁止用 Memory store（Mutex 会串行化，测不到）
```

- [ ] **Step 3: 运行确认失败**

Run: `cargo test -p forge-module-messaging --test recipient_kind`
Expected: 编译失败 —— `Recipient` / `delivery_scope_key` 未定义。

- [ ] **Step 4: 落地 schema 与存储层**

1. 新增 `SCHEMA_SQL_V11` / `SCHEMA_SQL_V12`，SQL **逐字**采用 design §5.1.1 / §5.1.2；在 `lib.rs` 注册 `MigrationFragment::new(11, …)` / `new(12, …)`。
2. 宿主迁移（design §5.1.3）：`CREATE SEQUENCE` **必须早于** `nextval`；版本 = max+1。
3. `inbox.rs`：全部方法改 `&Recipient`；  
   `rg "user_id = \$1" crates/modules/forge-module-messaging/src/inbox.rs` → **0 命中**；每条 WHERE 同时含 `recipient_kind` 与 `user_id`。
4. `campaign.rs` / optout store：读写与唯一索引全部带 `recipient_kind`。
5. `migrations.rs`：更新 append-only 测试——既有 23–28 文本不变，新迁移在末尾。

- [ ] **Step 5: 运行确认通过**

Run: `cargo test -p forge-module-messaging --test recipient_kind --test recipient_kind_pg --test inbox_ops`
Expected: PASS（含 PG 并发用例；无 DB 时 PG 文件 skip，但 Memory 隔离用例必须绿）。

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-messaging crates/modules/forge-module-messaging-api apps/forge-admin/server/src/database/migrations.rs
git commit -m "$(cat <<'EOF'
feat(messaging): thread recipient kind through inbox, deliveries and snapshots

EOF
)"
```

---

### Task 1b: `messaging_preferences` 表与 store

**Files:**
- Create or Modify: `crates/modules/forge-module-messaging/src/preferences.rs`（若过小可并入 `unsubscribe.rs`，但须有清晰模块边界）
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`、consent/决策路径（现有 `ConsentPolicy` / publisher 再检查点）
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`（偏好 DTO / 状态枚举）
- Test: 新建 `tests/preferences.rs`

**Interfaces:**
- Produces:
  - `SCHEMA_SQL_V13`:
    ```sql
    CREATE TABLE IF NOT EXISTS messaging_preferences (
      recipient_kind TEXT NOT NULL,
      recipient_id   TEXT NOT NULL,
      category       TEXT NOT NULL,
      channel        TEXT NOT NULL,
      state          TEXT NOT NULL CHECK (state IN ('allowed', 'denied')),
      updated_at     BIGINT NOT NULL,
      PRIMARY KEY (recipient_kind, recipient_id, category, channel)
    );
    ```
  - `PreferenceStore::{get, set, list}(&Recipient, …)`
  - 决策顺序（写入 fan-out / deliver 前）：`suppression → optout(marketing) → preference(category,channel) → template`
  - `security` / `system` 设 `denied` → 调用方得可映射为 **422** 的错误

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn preference_deny_blocks_announce_in_app_but_optout_still_marketing_only();
#[tokio::test]
async fn security_or_system_deny_is_rejected();
#[tokio::test]
async fn preference_is_scoped_by_recipient_kind();
```

- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现 V13 + store；接线到既有 consent 链，不重写 OUT 的 suppression/optout。**
- [ ] **Step 4: 运行确认通过** — `cargo test -p forge-module-messaging --test preferences --test consent`
- [ ] **Step 5: Commit** `feat(messaging): category-channel preferences beside optout`

---

### Task 2: `seq` 游标与 gap 补投

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/inbox.rs`、`routes.rs`
- Modify: `apps/forge-admin/server/src/http/realtime.rs`（约 L91：`Lagged(_) => continue`）
- Test: `crates/modules/forge-module-messaging/tests/inbox_ops.rs`、新建 `tests/cursor.rs`；`apps/forge-admin/server/tests/realtime_auth.rs`

**Interfaces:**
- Consumes: Task 1 的 `Recipient`、宿主迁移的 `seq`
- Produces:
  - `InboxRecord.seq: i64`
  - `InboxStore::list_since(&Recipient, after_seq: Option<i64>, limit: u32) -> InboxFuture<Vec<InboxRecord>>`
  - `GET /admin/messaging/inbox` 接受 `after_seq`，返回 `seq ASC`
  - WS 帧 `{"type":"realtime.gap","after_seq":i64}`

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn list_since_returns_strictly_increasing_seq_without_gap();
#[tokio::test]
async fn list_since_with_after_seq_beyond_max_returns_empty_not_error();
#[tokio::test]
async fn list_since_with_after_seq_zero_returns_from_head();
```
`realtime_auth.rs`：
```rust
#[tokio::test]
async fn lagged_subscriber_receives_gap_frame_with_last_seq();
// 用 65 条消息打满 broadcast 容量 64；断言 realtime.gap 且 after_seq == 最后已送达 seq
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p forge-module-messaging --test cursor`
Expected: 编译失败或断言失败（`list_since` / `seq` 未就绪）。

- [ ] **Step 3: 实现**

- `list_since`：`WHERE recipient_kind=$1 AND user_id=$2 AND seq > $3 ORDER BY seq ASC LIMIT $4`（`after_seq` 缺省视为 0）。
- `realtime.rs`：维护 `last_sent_seq`；`Lagged(_) =>` 发 gap 帧后 `continue`，禁止静默丢弃。
- 运营 inbox HTTP：解析 `after_seq`，走 `list_since`。

- [ ] **Step 4: 运行确认通过**

Run: `cargo test -p forge-module-messaging --test cursor --test inbox_ops`  
Run: `cargo test -p forge-admin-server --test realtime_auth`

- [ ] **Step 5: Commit** `feat(messaging): seq cursor and realtime gap signalling`

---

### Checkpoint: after Tasks 1–2（含 1b）

- [ ] `cargo test -p forge-module-messaging -p forge-module-messaging-api -p forge-admin-server` 全绿
- [ ] `psql`: `SELECT count(*) FROM forge_notifications WHERE seq IS NULL` → 0
- [ ] `rg "user_id = \$1" crates/modules/forge-module-messaging/src/inbox.rs` → 0
- [ ] 手工：同一 id 字符串建运营行与会员行 → 两端互不可见
- [ ] 人工 review 后才进入 Phase B

---

# Phase B — C 端路由类与消息中心

### Task 3: `member_routes` 已认证路由类（ADR-029）

**Files:**
- Create: `crates/runtime/forge-auth/src/member.rs`、`docs/ADR/029-member-authenticated-route-class.md`
- Modify: `crates/runtime/forge-auth/src/lib.rs`、`crates/adapters/forge-web-axum/src/{contribution.rs,lib.rs}`、`crates/compose/forge-assembly/src/contributions.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Modify: `docs/STANDARDS.md`（槽位表）、`AGENTS.md`（Contribution 枚举）、`docs/PLATFORM-CONTRACTS.md`
- Test: 新建 `crates/runtime/forge-auth/tests/member_principal.rs`、`crates/compose/forge-assembly/tests/member_routes.rs`

**Interfaces:**
- Consumes: Task 1 的类型（本 Task 不依赖 inbox 行为）
- Produces:
  - `forge_auth::MemberPrincipal { member_id: String, test_only: bool }`
  - `forge_auth::MemberSessionResolver`（只接受 Bearer）
  - `forge_auth::MemberAuthState { resolver: Arc<dyn MemberSessionResolver> }`
  - `forge_auth::member_session_required(state) -> …Layer…`
  - `forge_web_axum::MemberRouterContribution { router, catalog }`
  - `ModuleContributions.member_routes`（第 14 字段；当前为 13）
  - `fn normalize_route_path(path: &str) -> String`（所有 `{…}` → `{}`）

- [ ] **Step 1: 建立全量基线**

Run: `cargo test --workspace --no-fail-fast`
Expected: 记录通过集合，作为加字段前的对照。

- [ ] **Step 2: 写失败的测试**
```rust
#[tokio::test]
async fn missing_bearer_returns_401_empty_body();
#[tokio::test]
async fn forge_session_cookie_is_not_accepted_on_member_routes();
#[tokio::test]
async fn valid_token_injects_principal_with_test_only();

#[test]
fn normalize_collapses_parameter_names() {
    assert_eq!(normalize_route_path("/a/{x}"), normalize_route_path("/a/{y}"));
}
#[test]
fn validate_rejects_cross_family_path_collision() {
    // /a/{x} in public_routes 与 /a/{y} in member_routes → Err
    // 同样测 protected ∩ member
}
```

- [ ] **Step 3: 运行确认失败。**
- [ ] **Step 4: 实现**

- 中间件只读 `Authorization`；失败一律 401 空体；`FromRequestParts` 只读 extensions。
- `validate()`：归一化路径后做 public / protected / member **两两**交集，非空即 `Err`。
- 宿主：`member_routes` 独立挂载 + `member_session_required` + **独立** rate limit（勿复用 public 的 120/60 覆盖假设）。
- `member_routes.catalog` 并入宿主总 catalog 再 `build_checked`。

- [ ] **Step 5: 运行确认通过**，并跑全量确认无回归。
- [ ] **Step 6: 写 ADR-029**，回答：为何是第三族而非 `scoped_routes{kind}`；谁保证每条路由被保护；已有 `aud:customer` 将来如何并入；为何不读 cookie。
- [ ] **Step 7: Commit** `feat(auth): member-authenticated route class (ADR-029)`

---

### Task 4: member 模块迁移到 `MemberPrincipal`

**Files:**
- Modify: `crates/modules/forge-module-member/src/auth.rs`、`lib.rs`
- Test: 新建 `crates/modules/forge-module-member/tests/member_routes.rs`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Consumes: Task 3 的 `MemberPrincipal` / `MemberSessionResolver` / `MemberRouterContribution`
- Produces: `MemberModule::resolver(&self) -> Arc<dyn MemberSessionResolver>`
- 迁入 `member_routes` 的 **4** 条：`/member/auth/{me,profile,verification/bind,logout}`
- 留在 `public_routes`：`verification/{send,login}`、`wechat/*`、`oauth/*`

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn me_uses_principal_extractor_and_returns_member();
#[tokio::test]
async fn disabled_member_cannot_logout(); // 行为变更：见 design §5.3.4
#[tokio::test]
async fn verification_login_still_reachable_without_token();
```

- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** 删 4 份手写 bearer；resolver 填充 `test_only`。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: CHANGELOG** 记录：禁用会员不再能 `logout` 撤销 token。
- [ ] **Step 6: Commit** `feat(member): principal-based routes`

---

### Task 5: C 端消息中心 API + 会员地址解析

**Files:**
- Create: `crates/modules/forge-module-messaging/src/member_routes.rs`
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`、`channels.rs`
- Modify: `apps/forge-admin/server/src/host.rs`、`minimal.rs`
- Test: 新建 `crates/modules/forge-module-messaging/tests/member_inbox.rs`

**Interfaces:**
- Consumes: Task 1（store）、Task 1b（preferences）、Task 3（`MemberPrincipal`）、Task 4（resolver）
- Produces（路径见 design §5.4）：
  - `GET /member/messages`
  - `GET /member/messages/{id}`（单次带谓词查询，404 无时序差）
  - `POST /member/messages/read` / `read-all`
  - `GET /member/messages/unread-count`
  - `GET|PUT /member/messaging/preferences`
  - `KindDispatchDirectory`、`host::MemberRecipientDirectory`（`test_only` → `None`）

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn member_reads_only_own_messages_and_404s_for_others();
#[tokio::test]
async fn test_only_member_cannot_read_announce_category();
#[tokio::test]
async fn unread_count_agrees_with_list_unread();
#[tokio::test]
async fn security_category_deny_returns_422();
#[tokio::test]
async fn member_directory_returns_none_for_test_only_member();
#[tokio::test]
async fn announce_in_app_deny_skips_inbox_row();
```

- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** 作用域一律取自 `MemberPrincipal`，不接受请求体/查询里的收件人 id。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: 鉴权矩阵** — 遍历 `member_routes.catalog.routes()`，无 token（POST/PUT 无 body）全部 401。
- [ ] **Step 6: Commit** `feat(messaging): C-end message center API`

---

### Checkpoint: after Tasks 3–5（Phase B 结束）

- [ ] `cargo test -p forge-module-member -p forge-auth -p forge-assembly -p forge-web-axum -p forge-admin-server` 全绿
- [ ] `powershell -File scripts/check-dep-edges.ps1` 通过（messaging 未依赖 member impl）
- [ ] 手工：会员登录 → `GET /member/messages` → 标已读 → `unread-count` 归零
- [ ] 手工：`PUT` preference deny `announce/in_app` → 再投递不落收件箱
- [ ] 人工 review 后才进入 Phase C

---

# Phase C — 投递真相与控制台

### Task 6: 投递真相、脱敏与新权限码

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`、`channels.rs`、`lib.rs`
- Modify: `CHANGELOG.md`
- Test: `crates/modules/forge-module-messaging/tests/routes_http.rs`

**Interfaces:**
- Produces:
  - `fn mask_address(raw: &str) -> String`、`fn mask_error(raw: &str) -> String`
  - `GET /admin/messaging/campaigns/{id}` → `progress { pending, sending, sent, failed, skipped, uncertain }` + 派生 `truth`
  - 权限码 `messaging.delivery.pii` + `button_seed`
  - **不得**新增任何 `outcome` / 持久化「已送达」字段

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn campaign_progress_is_in_flight_while_deliveries_are_pending();
#[tokio::test]
async fn deliveries_address_and_error_are_masked_without_pii_permission();
#[tokio::test]
async fn deliveries_address_is_plaintext_with_pii_permission();
#[tokio::test]
async fn export_header_lists_redacted_columns();
```

- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** `progress` **读取时**聚合；总状态 `in_flight` 当仍有 pending/sending。日志侧地址掩码（若 OUT 已做则写回归断言即可）。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: 权限节点** — `permission_codes()` + `button_seed`；`cargo test -p forge-admin-server --test menu_coverage`
- [ ] **Step 6: CHANGELOG** — `GET /deliveries` 默认脱敏；`include_address=1` + `messaging.delivery.pii` 逃逸。
- [ ] **Step 7: Commit** `feat(messaging): computed delivery truth and PII masking`

---

### Task 7: 运营控制台

**Files:**
- Modify: `apps/forge-admin/web/src/modules/ops/messaging/campaigns/page.tsx`
- Modify: `apps/forge-admin/web/src/modules/ops/messaging/deliveries/page.tsx`
- Modify: `apps/forge-admin/web/src/modules/ops/messaging/inbox/page.tsx`
- Create: `apps/forge-admin/web/src/modules/ops/messaging/suppressions/page.tsx`（+ `meta.ts`）
- Create: `apps/forge-admin/web/src/modules/ops/messaging/use-unread-count.ts`（或同目录 hook 文件）
- Modify: `apps/forge-admin/web/src/core/query/keys.ts`
- Modify: `apps/forge-admin/web/src/core/menu/runtime.ts`、`apps/forge-admin/web/src/runtime/menu-context.tsx`
- Modify: `apps/forge-admin/web/src/layout/NotificationBell.tsx`
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`（`ops.messaging.suppressions` MenuSeed；`messaging.preference.manage` button；既有 suppression button 从 deliveries 迁入 suppressions，**权限码不变**）
- Test: `apps/forge-admin/web/tests/pages/messaging-*.test.tsx`

**Interfaces:**
- Consumes: Task 2（`after_seq` / gap）、Task 6（`progress` / 掩码）
- Produces:
  - `adminQueryKeys.messaging.unreadCount()`
  - `useUnreadCount()` = `useQuery` + `refetchInterval`（不新增第二套缓存）
  - `toNavTree`：**保持纯函数**；增加可选 `badgeOf?: (node) => { badgeDot?, badgeText? } | null`（或等价 options 对象），默认行为与现签名兼容；`menu-context` 接入 unread
  - 抑制名单独立页

- [ ] **Step 1: 写失败的测试**（vitest）
```tsx
it("polls campaign detail while status is queued or sending");
it("shows in_flight rather than accepted while deliveries are pending");
it("renders unread count in the menu badge and document title");
it("hides the suppress delete action without messaging.suppression.manage");
it("refetches with after_seq after a realtime gap frame");
```

- [ ] **Step 2: 运行确认失败**

Run: `pnpm --filter forge-admin-web test -- tests/pages/messaging-campaigns.test.tsx`

- [ ] **Step 3: 实现**

- campaign 详情在 `queued|sending` / `truth===in_flight` 时用 TanStack `refetchInterval`。
- `NotificationBell`：收到 `realtime.gap` 后先 `GET inbox?after_seq=` 再恢复实时，禁止只 `load()`。
- 跑 `pnpm --filter forge-admin-web run check:layers` 与 `node scripts/check-admin-frontends.mjs`。

- [ ] **Step 4: 运行确认通过**

Run: `pnpm --filter forge-admin-web test -- tests/pages/`  
Run: `node scripts/check-admin-frontends.mjs`

- [ ] **Step 5: Commit** `feat(admin): messaging console liveness, badges and suppressions page`

---

### Checkpoint: after Task 7（完成）

- [ ] 全量 `cargo test --workspace --no-fail-fast` 与 Task 3 Step 1 基线一致或更好
- [ ] `powershell -File scripts/check-standards.ps1`
- [ ] `powershell -File scripts/check-dep-edges.ps1`
- [ ] `node scripts/check-admin-frontends.mjs`
- [ ] Spec §7 行为断言 1–12 均有归属 Task（本计划映射：1→T1，2–3→T2，4–5→T3/T5，6–8→T5/T1b，9–10→T6，11→T1，12→T1）
- [ ] 手工：50 人 campaign → 详情从 `in_flight` 走到 `accepted`/`partial`，无需手刷
- [ ] 手工：无 `pii` 导出掩码；授权后明文

---

## Spec 覆盖对照（自检）

| Spec 项 | Task |
|---|---|
| §5.1 身份维度 + 宿主 seq | Task 1 |
| §5.2 seq / gap | Task 2 |
| §5.3 member_routes + ADR-029 | Task 3 |
| §5.3.4 member 4 路由迁移 | Task 4 |
| §5.4 C 端 API + test_only | Task 5 |
| §5.4 preferences 表与决策序 | Task 1b + Task 5 |
| §5.5 控制台 / 脱敏 / 抑制页 | Task 6 + Task 7 |
| §7#11 并发 PG 双发 | Task 1 |
| §6 CHANGELOG 行为破坏 | Task 4 + Task 6 |
| 非目标（C 端 WS / C 端前端应用 / 排期等） | 明确不进 Task |
