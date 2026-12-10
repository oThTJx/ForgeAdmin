# C 端消息中心 + 收件人身份维度 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` when it is in this session's skill catalog (advanced bundle); otherwise use `executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 给消息系统加上收件人身份维度，交付 C 端消息中心，并把 C 端路由收敛到一个默认安全的已认证路由类。

**Architecture:** 沿用 OUT 已建的收件箱/投递/幂等机制，只把 `recipient_kind` 并入它们的键；C 端读取面与 `member_routes` 贡献族是本计划新增的部分。投递真相一律在**读取时**由 delivery 聚合，绝不落存储字段。

**Tech Stack:** Rust / Axum / sqlx-postgres / `forge-module-messaging{,-api}` / `forge-auth` / `forge-assembly` / `forge-web-axum` / React + TanStack Query + Ant Design。

**Spec:** `docs/superpowers/specs/2026-12-10-cend-message-center-design.md`

## 硬前置

**`docs/superpowers/plans/2026-12-10-sms-email-outbound-pipeline.md` 必须已经执行完毕。** Task 1 直接修改该计划新建的 `messaging_campaign_recipients`、`messaging_optouts`、`messaging_deliveries.recipient_kind` 相关表与索引，并复用它的幂等 store。执行前必须重新读取：

```powershell
Select-String -Path crates\modules\forge-module-messaging\src\lib.rs -Pattern 'MigrationFragment::new'
Select-String -Path apps\forge-admin\server\src\database\migrations.rs -Pattern 'Migration::new\('
```

以实际最大片段号/迁移号为准——本计划写作时假设模块片段从 **v9** 起、宿主迁移取执行时 max+1。

## Global Constraints

- 模块迁移片段不得复用 5–8（OUT §11:602 已占 8）；本计划用 **v9**（campaigns/recipients/deliveries）与 **v10**（optouts）。
- 宿主迁移版本 = 执行时 `migrations.rs` 最大值 + 1。**同时重命名** `migrations.rs:324` 的 append-only 测试（它现在叫 `..._ends_with_the_rbac_v2_index()`），并把 23/24 的断言改为"文本不变"而非"是最后一行"。
- `forge_notifications` 6 号迁移文本冻结，只增列/索引。
- `check-dep-edges.ps1:143,146` 双向禁止 `messaging` ↔ `member` 依赖：会员地址解析必须在**宿主**实现。
- 每个新权限码必须有 `button_seed`（`menu_coverage`），否则 CI 红。
- 会员路由只接受 `Authorization: Bearer`，**不读** `forge_session` cookie。
- 既有测试必须持续通过：`campaign_flow`、`channel_delivery`、`consent`、`inbox_ops`、`routes_http`、`realtime_auth`、OUT 计划新增的全部套件。

## Review Focus

| # | 输入 / 条件 | 合理预期 |
|---|---|---|
| 1 | 运营用户与会员使用同一 id 字符串 | 六个入口（page/unread_counts/mark_read/mark_all_read/delete/clear_read）全部互不可见 |
| 2 | delivery 仍为 `pending` 时查看 campaign | 显示 `in_flight`，**绝不**显示 `accepted`（第一版致命缺陷的回归点） |
| 3 | 路径参数同名不同名（`/a/{x}` vs `/a/{y}`）跨两族 | 启动失败，不是运行时 panic |
| 4 | `test_only` 会员登录后读消息 | 只能读 `system`/`security`；其地址解析返回 `None`，不投递真实邮箱 |
| 5 | 带 `pii` 权限与不带权限分别导出投递 | 前者明文，后者 `address` 与 `error` 均掩码且表头声明脱敏列 |

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| OUT 未执行导致 Task 1 改的表不存在 | High | 硬前置 + 执行前重读片段号；Task 1 Step 1 第一个动作就是确认表存在 |
| 换主键在非空表上锁表 | Med | 执行前 `count(*)`；大表走"加列+新建唯一索引+三步切换" |
| `ModuleContributions` 加字段波及全仓编译 | Med | Task 3 Step 1 先跑全量基线 |
| 归一化互斥规则误伤既有路由 | Med | 先以只收集不报错的模式跑一次，确认既有三族无冲突再启用 |
| 硬前置被跳过导致"设计对了但表对不上" | High | Task 1 的测试第一条就是 `recipient_kind` 列存在性断言 |

## Open Questions

None。第一轮评审提出的 20 条已逐条处置：编号改 029、迁移从 v9 起、SQL 顺序修正、9 处谓词逐条补、validate 归一化三族、`test_only` 进 principal、退订/偏好不合并、限流单独挂、进度改为读取时计算、两种误报（member token 冒充运营、messaging→member 依赖边）已证伪。

---

## File Structure

| 文件 | 责任 |
|---|---|
| `crates/modules/forge-module-messaging-api/src/lib.rs` | `RecipientKind` / `Recipient` / `notify_recipient` |
| `crates/modules/forge-module-messaging/src/campaign.rs` | `SCHEMA_SQL_V9`、`SCHEMA_SQL_V10`、targets/deliveries 的 kind 维度 |
| `crates/modules/forge-module-messaging/src/inbox.rs` | `Recipient` 化 + `seq` 游标 + 9 处谓词 |
| `crates/modules/forge-module-messaging/src/member_routes.rs` | **新建**：C 端 6 条路由 |
| `crates/modules/forge-module-messaging/src/routes.rs` | 运营侧 `after_seq`、进度视图、脱敏 |
| `crates/modules/forge-module-messaging/src/channels.rs` | 日志地址掩码 |
| `crates/runtime/forge-auth/src/member.rs` | **新建**：`MemberPrincipal` / resolver / 中间件 |
| `crates/adapters/forge-web-axum/src/contribution.rs` | `MemberRouterContribution` |
| `crates/compose/forge-assembly/src/contributions.rs` | 第 14 字段 + `merge` + 归一化互斥 |
| `crates/modules/forge-module-member/src/auth.rs` | 实现 resolver + 迁 5 路由 |
| `apps/forge-admin/server/src/database/migrations.rs` | 新增宿主迁移 + 重命名/修正断言 |
| `apps/forge-admin/server/src/wiring/route_mount.rs` | 挂 `member_routes` + rate limit |
| `apps/forge-admin/server/src/http/realtime.rs` | `Lagged` → `realtime.gap` |
| `apps/forge-admin/server/src/host.rs` | `MemberRecipientDirectory`、`KindDispatchDirectory` |
| `apps/forge-admin/server/src/minimal.rs` | 同步 slot 装配（`minimal_messaging_slots`） |
| `docs/ADR/029-member-authenticated-route-class.md` | **新建** |
| `apps/forge-admin/web/src/admin/modules/messaging/*` | 控制台 |
| `apps/forge-admin/web/src/admin/query/keys.ts` | `unreadCount()` |

---

# Phase A — 身份维度与游标

### Task 1: 收件人身份维度贯穿

**Files:**
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`
- Modify: `crates/modules/forge-module-messaging/src/campaign.rs`、`inbox.rs`、`lib.rs`
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Test: `crates/modules/forge-module-messaging/tests/inbox_ops.rs`、新建 `tests/recipient_kind.rs`、`tests/recipient_kind_pg.rs`

**Interfaces:**
- Consumes: OUT 已建好的 `messaging_campaign_recipients`、`messaging_optouts`、`messaging_deliveries`
- Produces:
  - `messaging_api::RecipientKind { Operator, Member }`、`Recipient { kind, id }`
  - `InboxStore::{create,page,list_since,unread_counts,mark_read,mark_unread,mark_all_read,delete,clear_read}(…, &Recipient, …)`
  - `InboxRecord.recipient_kind: String`
  - `campaign::SCHEMA_SQL_V9`、`campaign::SCHEMA_SQL_V10`
  - `delivery_scope_key(kind: RecipientKind, campaign_id: &str, recipient_id: &str) -> String`（与 OUT 的 inbox 哈希同源，仅多一段 kind）

- [ ] **Step 1: 确认前置表存在**

```powershell
psql "$env:FORGE_DATABASE_URL" -c "\d messaging_campaign_recipients" -c "\d messaging_optouts" -c "\d messaging_deliveries"
```
Expected: 三张表存在且 `messaging_campaign_recipients` 主键为 `(campaign_id, user_id)`。**不存在则停止**——OUT 未执行。

- [ ] **Step 2: 写失败的测试**

`tests/recipient_kind.rs`：
```rust
#[tokio::test]
async fn same_id_string_is_isolated_across_the_six_entry_points() {
    let store = MemoryInboxStore::new();
    let op = Recipient { kind: RecipientKind::Operator, id: "shared".into() };
    let mb = Recipient { kind: RecipientKind::Member,   id: "shared".into() };
    store.create(InboxRecord::new(&op, "t", "b", 1)).await.unwrap();
    assert_eq!(store.page(&mb, InboxFilter::page(0, 10)).await.unwrap().1, 0);
    assert!(store.unread_counts(&mb).await.unwrap().iter().all(|c| c.unread == 0));
    assert_eq!(store.mark_read(&mb, &[/* op 的行 id */], 2).await.unwrap(), 0);
    assert_eq!(store.mark_all_read(&mb, 3).await.unwrap(), 0);
    assert_eq!(store.delete(&mb, &[/* op 的行 id */]).await.unwrap(), 0);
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
async fn v9_v10_are_idempotent_on_rerun();
```

- [ ] **Step 3: 运行确认失败**

Run: `cargo test -p forge-module-messaging --test recipient_kind`
Expected: 编译失败 —— `Recipient` / `delivery_scope_key` 未定义。

- [ ] **Step 4: 落地 schema 与存储层**

按 spec §5.1.1（`SCHEMA_SQL_V9`）、§5.1.2（`SCHEMA_SQL_V10`）、§5.1.3（宿主迁移）逐字落地。**注意宿主迁移里 `CREATE SEQUENCE` 必须早于 `nextval`**。
`inbox.rs`：全部方法改 `&Recipient`；用 `grep -n "user_id = \$1" crates/modules/forge-module-messaging/src/inbox.rs` 确认 **0 命中**，每条 WHERE 同时含 `recipient_kind` 与 `user_id`。
`campaign.rs`：`save_delivery` / `list_deliveries` / `delivery_stats` 全部带 `recipient_kind`；唯一索引按 spec §5.1.1 重建。
`migrations.rs`：新增宿主迁移；**重命名** append-only 测试为 `host_ledger_is_append_only_and_preserves_frozen_text()`，断言由"最后一行是 X"改为"23/24 文本不变 且 新迁移在末尾"。

- [ ] **Step 5: 运行确认通过**

Run: `cargo test -p forge-module-messaging --test recipient_kind --test recipient_kind_pg --test inbox_ops`
Expected: PASS。

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-messaging crates/modules/forge-module-messaging-api apps/forge-admin/server/src/database/migrations.rs
git commit -m "feat(messaging): thread recipient kind through inbox, deliveries and snapshots"
```

---

### Task 2: `seq` 游标与 gap 补投

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/inbox.rs`、`routes.rs`
- Modify: `apps/forge-admin/server/src/http/realtime.rs:83-95`
- Test: `crates/modules/forge-module-messaging/tests/inbox_ops.rs`、新建 `tests/cursor.rs`；`apps/forge-admin/server/tests/realtime_auth.rs`

**Interfaces:**
- Consumes: Task 1 的 `Recipient`、`seq` 列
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
`realtime_auth.rs` 补：
```rust
#[tokio::test]
async fn lagged_subscriber_receives_gap_frame_with_last_seq();
```
（用 65 条消息打满 `broadcast` 容量 64，断言收到 `realtime.gap` 且 `after_seq` 等于最后一条已送达的 seq。）

- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** `list_since` 用 `seq > $2 ORDER BY seq ASC LIMIT $3`；`realtime.rs` 的 `Lagged(_) => continue` 改为记录 `last_sent_seq` 并发送 gap 帧。
- [ ] **Step 4: 运行确认通过**（两个测试文件）。
- [ ] **Step 5: Commit** `feat(messaging): seq cursor and realtime gap signalling`

---

### Checkpoint: after Tasks 1–2

- [ ] `cargo test -p forge-module-messaging -p forge-module-messaging-api -p forge-admin-server` 全绿
- [ ] `psql`: `SELECT count(*) FROM forge_notifications WHERE seq IS NULL` → 0
- [ ] 手工：同一 id 字符串建运营行与会员行 → 两端 `GET /admin/messaging/inbox` 互不可见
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
- Consumes: Task 1 的类型
- Produces:
  - `forge_auth::MemberPrincipal { member_id: String, test_only: bool }`
  - `forge_auth::MemberSessionResolver`（只接受 Bearer）
  - `forge_auth::MemberAuthState { resolver: Arc<dyn MemberSessionResolver> }`
  - `forge_auth::member_session_required(state) -> middleware::FromFnLayer<…>`
  - `forge_web_axum::MemberRouterContribution { router, catalog }`
  - `ModuleContributions.member_routes`（第 14 字段）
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
- [ ] **Step 4: 实现。** 中间件只读 `Authorization`；失败一律 401 空体；`FromRequestParts` 只读 extensions。`validate()` 用归一化路径做三族两两交集。`member_routes.catalog` 并入宿主总 catalog 再 `build_checked`（`wiring/http.rs:70-72`）。
- [ ] **Step 5: 运行确认通过**，并跑全量确认无回归。
- [ ] **Step 6: 写 ADR-029**，回答：为何是第三族而非 `scoped_routes{kind}`；谁保证每条路由被保护（单一挂载点 + 归一化互斥 + 401 矩阵 + OpenAPI）；已有 `aud:customer` 身份将来如何并入；为何不读 cookie。
- [ ] **Step 7: Commit** `feat(auth): member-authenticated route class (ADR-029)`

---

### Task 4: member 模块迁移到 `MemberPrincipal`

**Files:**
- Modify: `crates/modules/forge-module-member/src/auth.rs`、`lib.rs`
- Test: 新建 `crates/modules/forge-module-member/tests/member_routes.rs`

**Interfaces:**
- Consumes: Task 3 的 `MemberPrincipal` / `MemberSessionResolver` / `MemberRouterContribution`
- Produces: `MemberModule::resolver(&self) -> Arc<dyn MemberSessionResolver>`

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn me_uses_principal_extractor_and_returns_member();
#[tokio::test]
async fn disabled_member_cannot_logout();     // 行为变更，见 spec §5.3.4
#[tokio::test]
async fn verification_login_still_reachable_without_token();  // 留在 public
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** 4 条路由迁入 `member_routes`；删 4 份手写 bearer；`verification/{send,login}`、`wechat/*`、`oauth/*` 留 public。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `feat(member): principal-based routes`

---

### Task 5: C 端消息中心 API + 会员地址解析

**Files:**
- Create: `crates/modules/forge-module-messaging/src/member_routes.rs`
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`、`crates/modules/forge-module-messaging-api/src/lib.rs`、`crates/modules/forge-module-messaging/src/channels.rs`
- Modify: `apps/forge-admin/server/src/host.rs`、`minimal.rs`
- Test: 新建 `crates/modules/forge-module-messaging/tests/member_inbox.rs`

**Interfaces:**
- Consumes: Task 1（store）、Task 3（`MemberPrincipal`）、Task 4（resolver）
- Produces:
  - 6 条 C 端路由（spec §5.4）
  - `KindDispatchDirectory::new(operator: Arc<dyn RecipientDirectory>, member: Arc<dyn RecipientDirectory>)`
  - `host::MemberRecipientDirectory`（读 `Member.email` / `Member.mobile`；`test_only` 返回 `None`）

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
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** 作用域一律取自 `MemberPrincipal`，不接受请求参数里的收件人 id；单条查询用带谓词的一次往返。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: 鉴权矩阵**

加一条遍历 `member_routes.catalog.routes()` 的用例：对每条路由发无 token 请求（POST/PUT 不带 body），断言全部 401。
Expected: 无一例外。

- [ ] **Step 6: Commit** `feat(messaging): C-end message center API`

---

### Checkpoint: after Tasks 3–5（Phase B 结束）

- [ ] `cargo test -p forge-module-member -p forge-auth -p forge-assembly -p forge-web-axum -p forge-admin-server` 全绿
- [ ] `check-dep-edges.ps1` 通过（确认 messaging 未依赖 member 的 impl）
- [ ] 手工：会员登录 → `GET /member/messages` → 标已读 → `unread-count` 归零
- [ ] 人工 review 后才进入 Phase C

---

# Phase C — 投递真相与控制台

### Task 6: 投递真相、脱敏与新权限码

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`、`channels.rs`、`lib.rs`
- Test: `crates/modules/forge-module-messaging/tests/routes_http.rs`

**Interfaces:**
- Produces:
  - `fn mask_address(raw: &str) -> String`、`fn mask_error(raw: &str) -> String`
  - `GET /admin/messaging/campaigns/{id}` 返回 `progress { pending, sending, sent, failed, skipped, uncertain }` 与派生 `truth`
  - 权限码 `messaging.delivery.pii` + 对应 `button_seed`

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
- [ ] **Step 3: 实现。** `progress` 由 delivery 聚合**读取时计算**，总状态返回 `in_flight`；**不得**新增任何 `outcome` 列。掩码正反两向都可被权限切换。日志侧 `tracing::info!(to = %mask_address(to))`。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: 补权限节点**（`permission_codes()` 加码 + `button_seed`），跑 `cargo test -p forge-admin-server --test menu_coverage`。
Expected: PASS。
- [ ] **Step 6: Commit** `feat(messaging): computed delivery truth and PII masking`

---

### Task 7: 运营控制台

**Files:**
- Modify: `apps/forge-admin/web/src/admin/modules/messaging/{campaigns,deliveries,inbox}.tsx`、`NotificationBell.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/messaging/{SuppressionsPage,use-unread-count}.tsx`
- Modify: `apps/forge-admin/web/src/admin/query/keys.ts`、`apps/forge-admin/web/src/admin/menu/runtime.ts`
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`（`ops.messaging.suppressions` MenuSeed + `messaging.preference.manage` button）
- Test: `apps/forge-admin/web/tests/pages/messaging-*.test.tsx`

**Interfaces:**
- Consumes: Task 2（`after_seq`）、Task 5（C 端契约仅作参考）、Task 6（`progress`、掩码）
- Produces: `adminQueryKeys.messaging.unreadCount()`、`useUnreadCount()`、`toNavTree(tree, { badgeOf })`

- [ ] **Step 1: 写失败的测试**（vitest）
```tsx
it("polls campaign detail while status is queued or sending");
it("shows in_flight rather than accepted while deliveries are pending");
it("renders unread count in the menu badge and document title");
it("hides the suppress delete action without messaging.suppression.manage");
it("refetches with after_seq after a realtime gap frame");
```
- [ ] **Step 2: 运行确认失败。** Run: `npm test -- --run tests/pages/messaging-campaigns.test.tsx`
- [ ] **Step 3: 实现。** `useUnreadCount()` 必须是 `useQuery` + `refetchInterval`（不新增第二套缓存）；`toNavTree` 保持纯函数，badge 由注入的 `badgeOf` 提供。
- [ ] **Step 4: 运行确认通过。** Run: `npm test -- --run tests/pages/` + `node scripts/check-admin-frontends.mjs`
- [ ] **Step 5: Commit** `feat(admin): messaging console liveness, badges and suppressions page`

---

### Checkpoint: after Task 7（完成）

- [ ] 全量 `cargo test --workspace --no-fail-fast` 与 Task 3 Step 1 的基线一致或更好
- [ ] `check-standards.ps1`、`check-dep-edges.ps1`、`check-admin-frontends.mjs` 全绿
- [ ] 手工：发一条 50 人 campaign → 详情页进度从 `in_flight` 自动走到 `accepted`/`partial`，无需手动刷新
- [ ] 手工：无 `pii` 权限账号导出 → 地址与错误均掩码；给权限后导出 → 明文