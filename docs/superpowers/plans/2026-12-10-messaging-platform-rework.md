# 消息平台重构 + C 端消息中心 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` when it is in this session's skill catalog (advanced bundle); otherwise use `executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让运营侧消息的交付语义可信、权限面闭合、同意可撤回，并在此基础上交付 C 端消息中心。

**Architecture:** 收件箱保持单一宿主表 `forge_notifications`，用 `recipient_kind` 区分运营会员；campaign 引入受众快照表 + 状态机（受理同步、扇出走 job、完成态由投递结果归纳）；C 端走新增的 `member_routes` 贡献族，由宿主统一挂 member 鉴权中间件，业务 handler 只声明 `MemberPrincipal`。

**Tech Stack:** Rust / Axum 0.7 / sqlx-postgres / `forge-module-messaging`（Module + Contribution）/ React + TanStack Query + Ant Design / 现有 `forge-jobs` 租约队列。

**Spec:** `docs/superpowers/specs/2026-12-10-messaging-platform-rework-design.md`

## Global Constraints

- 宿主迁移当前最大版本 **24**；新增从 **25** 开始，且必须同 commit 更新 `migrations.rs` 里 `last.version == 24` 的断言。
- `messaging` 模块片段已用到 **v4**；本轮按序分配 **v5**（campaigns+deliveries 列）、**v6**（`messaging_campaign_targets`）、**v7**（`messaging_preferences`），不得重复 local version。
- `forge_notifications` 的 6 号迁移文本冻结，只允许新增列/索引。
- `messaging` 不得依赖 `forge-module-system` 或 `forge-module-member` 的 impl，只走 `-api` 与 `forge-auth`。
- 所有改动后必跑：`check-standards.ps1`、`check-dep-edges.ps1`、`check-admin-frontends.mjs`（前端改动时）。
- 既有测试必须持续通过：`campaign_flow`、`channel_delivery`、`consent`、`inbox_ops`、`routes_http`、`realtime_auth`。
- 权限码只增（`messaging.delivery.pii`），既有码语义不变。

## Review Focus

| # | 输入 / 条件 | 合理预期 |
|---|---|---|
| 1 | sweeper 重入队与手工 retry 并发 | 每个 `(campaign, recipient, channel)` 最多一条 inbox 行，不重复推送 |
| 2 | `scheduled_at` 为过去 / 未来 / 空 / 跨时区 | 过去→立即 `queued`；未来→`scheduled` 不动；空→`queued`；一律按 UTC 比较 |
| 3 | 快照后会员被禁用或删除 | 该 target 记 `skipped/unreachable`，不 500，不阻塞其余收件人 |
| 4 | 空 `sms_body` / 超长正文 / 空标题 | 空 SMS 正文回退到 `body`；超长按渠道上限拒绝（`Invalid`），不静默截断；空标题拒绝 |
| 5 | `after_seq` 越界（0 / 未来值 / 已删除行的 seq） | 返回空页或全量首页，不报错、不 500 |

（每条对应的测试写在其归属任务的步骤里，见 Task 1/2/4/6。）

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| 状态机是本计划唯一真正的新逻辑，出错面最大 | High | Task 2 先写失败的收敛测试再实现；Task 2 的 checkpoint 前必须跑并发测试 |
| `ModuleContributions` 加字段波及 17 个模块的 `contribute()` | Med | 加字段 + `..Default::default()` 用法不变；Task 10 第一步先跑全量 `cargo test` 建立基线 |
| `notify_recipient` 是必选方法，会破坏 `NoopMessagePublisher` 与测试替身 | Med | Task 6 一次性改所有实现，编译错误即为检查清单 |
| `seq` 回填在大表上锁表 | Med | 回填按 `created_at` 分批；Task 1 的验证步骤包含 `EXPLAIN` 干跑 |
| 脱敏 + 新权限码破坏外部调用方 | Med | 保留 `include_address=1`；CHANGELOG 标注 |
| 受众快照写放大 | Low | 500/批，只存 id |

## Open Questions

None — builder check 提出的 11 个问题已在 spec §5.2.0 / §5.2.7 / §5.4.1 / §5.4.3 / §5.1.3 逐条闭合。

---

## File Structure

| 文件 | 责任 |
|---|---|
| `crates/modules/forge-module-messaging/src/inbox.rs` | 收件箱读写 + `seq` 游标；按 `Recipient` 类型化，不再接受裸 `&str` |
| `crates/modules/forge-module-messaging/src/campaign.rs` | campaign/delivery/target 的 DDL 与 store（含 memory 孪生） |
| `crates/modules/forge-module-messaging/src/publisher.rs` | 受理、扇出、结算、重试分类、幂等 |
| `crates/modules/forge-module-messaging/src/prefs.rs` | **新建**：偏好表 DDL、决策函数、store |
| `crates/modules/forge-module-messaging/src/routes.rs` | 运营侧 HTTP + 归属规则 |
| `crates/modules/forge-module-messaging/src/member_routes.rs` | **新建**：C 端消息中心 HTTP |
| `crates/modules/forge-module-messaging/src/jobs.rs` | `messaging.deliver` + 新增 fanout / sweeper / dispatch |
| `crates/modules/forge-module-messaging/src/hub.rs` | 引用计数 + 无订阅者语义 |
| `crates/modules/forge-module-messaging-api/src/lib.rs` | `Recipient` / `RecipientKind` / `MessageBodies` / `Unavailable` / `notify_recipient` / kind-aware `RecipientDirectory` |
| `crates/runtime/forge-auth/src/member.rs` | **新建**：`MemberPrincipal` / `MemberSessionResolver` / `member_session_required` |
| `crates/adapters/forge-web-axum/src/contribution.rs` | `MemberRouterContribution` |
| `crates/compose/forge-assembly/src/contributions.rs` | 第 14 字段 + `merge` + `validate` 路径互斥 |
| `apps/forge-admin/server/src/database/migrations.rs` | host migration 25 + 版本断言 |
| `apps/forge-admin/server/src/wiring/route_mount.rs` | 挂 `member_routes` |
| `apps/forge-admin/server/src/http/realtime.rs` | `Lagged` → `realtime.gap` |
| `apps/forge-admin/server/src/host.rs` | 新 slot 装配、`MemberRecipientDirectory`、worker 能力位 |
| `crates/modules/forge-module-member/src/auth.rs` | 实现 resolver、迁 5 条路由 |
| `apps/forge-admin/web/src/admin/modules/messaging/*` | 控制台改进 |
| `apps/forge-admin/web/src/admin/query/keys.ts` | 补 `campaignOptions()` |

---

# Phase A — 底座可信

### Task 1: 收件箱双身份 + `seq` 游标

**Files:**
- Modify: `apps/forge-admin/server/src/database/migrations.rs`（新增 `Migration::new(25, "messaging-inbox-recipient-kind", …)`；更新 `last.version` 断言）
- Modify: `crates/modules/forge-module-messaging/src/lib.rs:98-105`（注册 v5 片段 + 导出新类型）
- Modify: `crates/modules/forge-module-messaging/src/campaign.rs`（新增 `SCHEMA_SQL_V5` 常量）
- Modify: `crates/modules/forge-module-messaging/src/inbox.rs`
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`（inbox 端点）
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`（`RecipientKind`、`Recipient`、`InboxMessage` 增列）
- Test: `crates/modules/forge-module-messaging/tests/inbox_ops.rs`、新建 `crates/modules/forge-module-messaging/tests/inbox_pg.rs`

**Interfaces:**
- Consumes: 无（首任务）
- Produces:
  - `forge_module_messaging_api::RecipientKind { Operator, Member }`
  - `forge_module_messaging_api::Recipient { kind: RecipientKind, id: String }`
  - `InboxStore::page(&self, recipient: &Recipient, filter: InboxFilter) -> InboxFuture<(Vec<InboxRecord>, u64)>`
  - `InboxStore::unread_counts(&self, recipient: &Recipient) -> InboxFuture<Vec<InboxCategoryCount>>`
  - `InboxStore::mark_read(&self, recipient: &Recipient, ids: &[String], now: u64) -> InboxFuture<u64>`
  - `InboxStore::mark_unread / mark_all_read / delete / clear_read / list_since(recipient, after_seq, limit)`
  - `InboxRecord.recipient_kind: String`、`InboxRecord.seq: i64`
  - `InboxFilter.after_seq: Option<i64>`

- [ ] **Step 1: 写失败的 store 测试**

在 `tests/inbox_ops.rs` 加：
```rust
#[tokio::test]
async fn operator_and_member_inboxes_are_isolated() {
    // 同一个 id 字符串在两种身份下互不可见
    let store = MemoryInboxStore::new();
    let op = Recipient { kind: RecipientKind::Operator, id: "u1".into() };
    let mb = Recipient { kind: RecipientKind::Member, id: "u1".into() };
    store.create(InboxRecord::new(&op, "ops", "b", 1)).await.unwrap();
    assert_eq!(store.page(&op, InboxFilter::page(0, 10)).await.unwrap().1, 1);
    assert_eq!(store.page(&mb, InboxFilter::page(0, 10)).await.unwrap().1, 0);
}

#[tokio::test]
async fn unread_points_are_dropped_for_other_recipient_kind() {
    // register_all_read / 批量已读不得跨身份生效
}
```
在 `tests/inbox_pg.rs`（`FORGE_DATABASE_URL` 未设时跳过，照抄 `tests/verification_pg.rs` 的 skip 模式）：
```rust
#[tokio::test]
async fn seq_backfill_orders_legacy_rows_by_created_at_then_id();
#[tokio::test]
async fn campaign_recipient_unique_index_rejects_duplicate_row();
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p forge-module-messaging --test inbox_ops`
Expected: 编译失败 —— `Recipient` 未定义 / `page` 签名不符。

- [ ] **Step 3: 加迁移与类型**

host migration 25 的 SQL 按 spec §5.1.1 逐字落地（`ADD COLUMN recipient_kind` → `ADD COLUMN seq BIGINT` → `CREATE SEQUENCE` → 按 `created_at, id` 的 `nextval` 回填 → `SET NOT NULL` → 三个索引）。
`SCHEMA_SQL_V5` 按 spec §5.1.3 逐字落地（campaigns 8 列 + deliveries 6 列 + 2 个索引 + `UPDATE … status='fanout'`）。
`InboxStore` 全部方法把 `user_id: &str` 换成 `&Recipient`；`list_since(&self, recipient, after_seq: Option<i64>, limit: u32)` 用 `seq > $2 ORDER BY seq ASC`。

- [ ] **Step 4: 运行确认通过**

Run: `cargo test -p forge-module-messaging --test inbox_ops && cargo test -p forge-module-messaging --test inbox_pg`
Expected: PASS（PG 组在无 `FORGE_DATABASE_URL` 时输出 skip 并 PASS）。

- [ ] **Step 5: 迁移干跑**

Run: `psql "$env:FORGE_DATABASE_URL" -c "\d forge_notifications"`，确认 `seq` 为 `bigint NOT NULL DEFAULT nextval(...)`、三个索引存在。
Expected: 无 `NULL` seq；`SELECT count(*) FROM forge_notifications WHERE seq IS NULL` 返回 0。

- [ ] **Step 6: Commit**

```bash
git add apps/forge-admin/server/src/database/migrations.rs \
  crates/modules/forge-module-messaging crates/modules/forge-module-messaging-api
git commit -m "feat(messaging): recipient-kind inbox with seq cursor backfill"
```

---

### Task 2: 受众快照 + 扇出 job + 完成态归纳

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/campaign.rs`（新增 `SCHEMA_SQL_V6`、`CampaignTarget`、6 个 store 方法及 memory 孪生）
- Modify: `crates/modules/forge-module-messaging/src/publisher.rs`（`publish_campaign` 改为受理；新增 `fan_out_chunk`、`settle_campaign`）
- Modify: `crates/modules/forge-module-messaging/src/jobs.rs`（新增 `messaging.campaign.fanout` handler）
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`（注册 job 定义）
- Test: `crates/modules/forge-module-messaging/tests/campaign_flow.rs`、新建 `tests/campaign_state.rs`

**Interfaces:**
- Consumes: Task 1 的 `Recipient`、`InboxStore::create`
- Produces:
  - `CampaignStore::save_targets(&self, campaign_id: &str, targets: &[CampaignTarget]) -> CampaignFuture<u64>`
  - `CampaignStore::list_pending_targets(&self, campaign_id: &str, cursor: u64, limit: u32) -> CampaignFuture<Vec<CampaignTarget>>`
  - `CampaignStore::mark_target(&self, campaign_id: &str, recipient: &Recipient, status: &str, reason: Option<&str>) -> CampaignFuture<()>`
  - `CampaignStore::target_counts(&self, campaign_id: &str) -> CampaignFuture<TargetCounts>`，`TargetCounts { total, pending, done, skipped }`
  - `CampaignStore::finish_campaign(&self, id: &str, outcome: &str, now: u64) -> CampaignFuture<()>`
  - `CampaignStore::stale_campaigns(&self, status: &str, older_than: u64, limit: u32) -> CampaignFuture<Vec<String>>`
  - `MessagingService::fan_out_chunk(&self, campaign_id: &str) -> MsgFuture<FanOutStep>`，`FanOutStep { more: bool }`
  - `JobDefinition::new("messaging.campaign.fanout").max_attempts(5).retryable(true)`

- [ ] **Step 1: 写失败的收敛测试**

`tests/campaign_state.rs`：
```rust
#[tokio::test]
async fn send_returns_queued_and_does_not_fan_out_inline() {
    // publish_campaign 后 inbox 为空、campaign.status == "queued"、targets == 受众数
}

#[tokio::test]
async fn one_delivery_storage_failure_yields_partial_not_stuck() {
    // 第 3 个 recipient 的 delivery 写入失败 → 逐块跑完后 status=="completed", outcome=="partial"
}

#[tokio::test]
async fn outcome_all_sent_when_no_failures() { }

#[tokio::test]
async fn outcome_is_partial_when_targets_skipped_by_preference() { }

#[tokio::test]
async fn fanout_is_idempotent_under_reentry() {
    // 同一 campaign 连跑两次 fan_out_chunk → inbox 行数不翻倍
}

#[tokio::test]
async fn disabled_or_deleted_recipient_is_skipped_unreachable_not_failed() {
    // 快照后会员被禁用 → target 记 skipped/unreachable，campaign 仍能 completed
}

#[tokio::test]
async fn concurrent_same_key_send_returns_one_campaign_not_500() {
    // 两个并发 publish_campaign 用同一 key → 唯一索引冲突被解析为幂等返回
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p forge-module-messaging --test campaign_state`
Expected: FAIL —— `save_targets` 等未定义。

- [ ] **Step 3: 实现快照 + 分块扇出 + 结算**

`publish_campaign`：解析受众 → `save_targets`（500/批）→ 置 `queued` → `queue.enqueue("messaging.campaign.fanout", {campaign_id})` → 返回 id。
`fan_out_chunk`：`list_pending_targets(cursor, 50)` → 逐个 `allow_send`（Task 7 前先用恒 allow 的桩）→ `inbox.create`（唯一索引冲突视为已存在，不报错）→ 非 InApp 写 delivery 并入队 → `mark_target` → `audience_cursor` 推进 → 有剩余则自入队，否则 `target_counts` + `finish_campaign`。
`settle_campaign`：按 spec §5.2.3 的 outcome 公式。

- [ ] **Step 4: 运行确认通过**

Run: `cargo test -p forge-module-messaging --test campaign_state --test campaign_flow`
Expected: PASS。

- [ ] **Step 5: Commit**

```bash
git commit -am "feat(messaging): audience snapshot + chunked fan-out with derived outcome"
```

---

### Task 3: sweeper、重试分类、无 worker 拒绝

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/jobs.rs`（`messaging.campaign.sweep`）
- Modify: `crates/modules/forge-module-messaging/src/publisher.rs`（`retry_deliveries` 分类 + `manual_retries`）
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`（`async_delivery_available` 字段 + slot）
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`（`ApiError::Unavailable`、`ChannelCapabilities.async_delivery`）
- Modify: `apps/forge-admin/server/src/host.rs`（注入 `role_plan.workers`）
- Test: 新建 `crates/modules/forge-module-messaging/tests/convergence.rs`

**Interfaces:**
- Consumes: Task 2 的 `stale_campaigns`、`finish_campaign`
- Produces:
  - `MessagingService::with_async_delivery(self, available: bool) -> Self`
  - `pub struct AsyncDeliverySlot(pub bool)`
  - `messaging.campaign.sweep` job（`max_attempts(1)`，不重试）

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn sweep_requeues_stale_fanout_without_duplicating_rows();
#[tokio::test]
async fn sweep_promotes_due_scheduled_campaign();
#[tokio::test]
async fn scheduled_matrix_past_due_now_and_null_scheduled_at() {
    // 过去 → 立即 queued；未来 → 保持 scheduled；NULL → 直接 queued；一律 UTC 比较
}
#[tokio::test]
async fn permanent_failure_is_not_retried_by_worker_but_can_be_retried_manually();
#[tokio::test]
async fn manual_retry_stops_at_five_attempts();
#[tokio::test]
async fn publish_campaign_without_worker_returns_unavailable();
```

- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** sweeper 三条规则按 spec §5.2.4；`failure_kind` 由 transport 错误分类（`Invalid`→permanent，其余→transient）；`async_delivery_available == false` 时 `publish_campaign` / `retry_deliveries` 返回 `Unavailable`。
- [ ] **Step 4: 运行确认通过**（三个测试文件一起跑）。
- [ ] **Step 5: Commit** `feat(messaging): convergence sweep, retry classification, worker guard`

---

### Checkpoint: after Tasks 1–3

- [ ] `cargo test -p forge-module-messaging -p forge-module-messaging-api` 全绿
- [ ] 手工推一条 campaign（`FORGE_DATABASE_URL` + 单进程）→ 观察到 `queued → fanout → completed` 且 `outcome` 正确
- [ ] 杀掉进程再重启 → sweeper 把 `fanout` 收敛，inbox 行不重复
- [ ] 人工 review 后才进入 Task 4

---

### Task 4: per-channel 文本

**Files:**
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`（`MessageBodies`）
- Modify: `crates/modules/forge-module-messaging/src/campaign.rs`（`CampaignRecord` 增 3 字段）
- Modify: `crates/modules/forge-module-messaging/src/publisher.rs`、`src/jobs.rs`（按渠道取文本）
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`（`CampaignIn` 接受 `bodies`，兼容旧 `title`/`body`）
- Test: `crates/modules/forge-module-messaging/tests/channel_delivery.rs`

**Interfaces:**
- Consumes: 无
- Produces: `MessageBodies { title, body, email_subject: Option<String>, email_body: Option<String>, sms_body: Option<String> }`，以及 `MessageBodies::for_channel(&self, ch: Channel) -> (&str, &str)`（subject, body）

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn email_uses_email_subject_and_body_when_present();
#[tokio::test]
async fn sms_falls_back_to_body_when_sms_body_absent();
#[tokio::test]
async fn empty_sms_body_falls_back_to_body();
#[tokio::test]
async fn overlong_sms_body_is_rejected_not_truncated();
#[tokio::test]
async fn empty_title_is_rejected();
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** 短信上限取常量 `SMS_MAX_CHARS = 1000`，超限返回 `ApiError::Invalid`。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `feat(messaging): per-channel message bodies`

---

### Task 5: 权限洞修补（assign / 归属 / PII）

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`（`permission_codes()` 加 `messaging.delivery.pii`）
- Test: `crates/modules/forge-module-messaging/tests/routes_http.rs`

**Interfaces:**
- Produces: `fn require_campaign_access(user: &CurrentUser, created_by: &str) -> Result<(), WebError>`；`fn mask_address(raw: &str) -> String`

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn inbox_assign_requires_manage_and_valid_target_user();
#[tokio::test]
async fn foreign_campaign_retry_requires_audience_all();
#[tokio::test]
async fn deliveries_address_is_masked_without_pii_permission();
#[tokio::test]
async fn deliveries_export_sets_pii_redacted_header_when_masked();
#[tokio::test]
async fn draft_listing_is_scoped_to_creator();
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** `require_draft_owner` 扩为 `require_campaign_access`（creator OR `audience_all`）；`deliveries` 默认掩码，`include_address=1` 且持 PII 码才明文；排序改 `created_at DESC, id DESC`。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `fix(messaging): close inbox-assign, retry-ownership and delivery-PII holes`

---

### Task 6: notify 幂等持久化 + 审计不吞错

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/publisher.rs`（删 `seen_keys`，改 `IdempotencyClaimStore`）
- Modify: `crates/modules/forge-module-messaging/src/campaign.rs`（`messaging_idempotency_claims` DDL，挂在 v5 片段末尾）
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`（所有 `let _ = audit.append` 改为 `?`；`/notify` 缺 key → 400）
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`（`notify_recipient` 必选方法）
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`（`NoopMessagePublisher` 实现 `notify_recipient`）
- Test: `crates/modules/forge-module-messaging/tests/routes_http.rs`、新建 `tests/idempotency.rs`

**Interfaces:**
- Produces: `trait IdempotencyClaimStore { fn claim(&self, key: &str, module: &str) -> CampaignFuture<bool> }`；`MessagePublisher::notify_recipient`（无默认实现）
- Consumes: Task 1 的 `Recipient`

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn same_notify_key_is_idempotent_across_store_recreation();
#[tokio::test]
async fn notify_without_idempotency_key_is_400();
#[tokio::test]
async fn audit_failure_aborts_send();
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** `claim` 用 `INSERT … ON CONFLICT DO NOTHING` + `rows_affected` 判定；审计改为事务内或失败即返回 500。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `fix(messaging): durable notify idempotency and fail-closed audit`

---

### Checkpoint: after Tasks 4–6

- [ ] `cargo test -p forge-module-messaging --test channel_delivery --test routes_http --test idempotency` 全绿
- [ ] 手工：无 PII 权限的账号打开投递页 → 地址为掩码；CSV 表头含 `pii_redacted=true`
- [ ] 手工：同一 `Idempotency-Key` 连发两次 `/notify` → 一条 inbox 行；重启服务后再发仍只有一条
- [ ] 人工 review 后才进入 Task 7

---

### Task 7: 偏好表 + 决策函数

**Files:**
- Create: `crates/modules/forge-module-messaging/src/prefs.rs`（`SCHEMA_SQL_V7`、`PreferenceStore`、`MemoryPreferenceStore`、`PgPreferenceStore`）
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`（注册 v7 + 导出）
- Modify: `crates/modules/forge-module-messaging/src/publisher.rs`（`allow_send` 接入扇出与 `deliver_channel`）
- Test: 新建 `tests/preferences.rs`

**Interfaces:**
- Produces:
  - `pub enum SendDecision { Allow, Deny(&'static str) }`
  - `pub fn decide(prefs: &[PreferenceRecord], suppressed: bool, category: MessageCategory, channel: Channel) -> SendDecision`
  - `PreferenceStore::list(&self, recipient: &Recipient) -> PrefFuture<Vec<PreferenceRecord>>`
  - `PreferenceStore::upsert_many(&self, recipient: &Recipient, items: &[(String, String, String)], now: u64) -> PrefFuture<()>`

- [ ] **Step 1: 写失败的测试**（表驱动，覆盖 spec §5.1.5 的 6 个格子）
```rust
#[test]
fn security_category_deny_is_ignored_for_email();
#[test]
fn announce_deny_blocks_in_app();
#[test]
fn address_suppression_blocks_email_but_not_in_app();
#[test]
fn system_category_deny_is_rejected_at_api_layer();   // 路由层 422
```
另在 `tests/preferences_pg.rs`（无 `FORGE_DATABASE_URL` 时跳过）加
`pg_preferences_upsert_is_idempotent_and_scoped_by_recipient()`，补齐 `PgPreferenceStore` 的 PG 覆盖。
`PgCampaignStore` 的 targets 方法同理放进 `tests/campaign_state_pg.rs`。
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现 `decide` 为纯函数**（无 IO，便于表驱动测试），store 只管持久化。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `feat(messaging): preference model and send-decision function`

---

### Task 8: 自助偏好路由 + one-click 退订

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`（`GET/PUT /admin/messaging/preferences`）
- Create: `crates/modules/forge-module-messaging/src/unsubscribe.rs`（HMAC token 签发/校验）
- Modify: `crates/modules/forge-module-messaging/src/channels.rs`（邮件头 `List-Unsubscribe`）
- Test: 新建 `tests/unsubscribe.rs`

**Interfaces:**
- Produces: `sign_token(secret, &Recipient, category) -> String`、`verify_token(secret, &str) -> Result<TokenClaims, ApiError>`；公开路由 `GET|POST /messaging/unsubscribe?token=`

- [ ] **Step 1: 写失败的测试**
```rust
#[test]
fn token_roundtrip_yields_recipient_and_category();
#[test]
fn tampered_token_is_rejected();
#[tokio::test]
async fn one_click_unsubscribe_writes_preference_deny_not_suppression();
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** token 载荷 `{kind,id,category}` + HMAC-SHA256；退订写 `messaging_preferences(state='denied')`，**不**写 suppressions（见 spec §5.1.5）。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `feat(messaging): self-service preferences and one-click unsubscribe`

---

### Task 9: 实时游标 + hub 回收

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/hub.rs`（引用计数 + 无订阅者语义）
- Modify: `apps/forge-admin/server/src/http/realtime.rs:83-95`（`Lagged` → `realtime.gap`）
- Modify: `crates/modules/forge-module-messaging/src/inbox.rs`（`list_since` 已在 Task 1）
- Test: 新建 `crates/modules/forge-module-messaging/tests/realtime.rs`、`apps/forge-admin/server/tests/realtime_auth.rs`

**Interfaces:**
- Produces: `RealtimeHub::subscribe(&self, recipient: &Recipient) -> broadcast::Receiver<Value>`；`subscriber_count(&self) -> usize`（测试用）

- [ ] **Step 1: 写失败的测试**
```rust
#[test]
fn sender_is_evicted_after_last_receiver_drops();
#[test]
fn publish_without_subscriber_does_not_panic_and_leaves_no_entry();
#[tokio::test]
async fn lagged_subscriber_receives_gap_frame();
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** sender map 存 `(Arc<()>, Sender)`，receiver drop 时 `Weak::strong_count == 0` 则移除；`Lagged` 分支发 `realtime.gap` 帧。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `fix(messaging): evict idle realtime senders and signal gaps`

---

### Checkpoint: after Tasks 7–9（Phase A 结束）

- [ ] `cargo test -p forge-module-messaging -p forge-module-messaging-api -p forge-admin-server` 全绿
- [ ] `check-standards.ps1`、`check-dep-edges.ps1` 通过
- [ ] 手工：给一个用户 `deny` 掉 `announce/in_app` → 新 campaign 不再给该用户产生 inbox 行
- [ ] 手工：邮件里出现 `List-Unsubscribe` 头，点开后可退订
- [ ] 人工 review 后才进入 Phase B

---

# Phase B — C 端

### Task 10: C 端已认证路由类

**Files:**
- Create: `crates/runtime/forge-auth/src/member.rs`
- Modify: `crates/runtime/forge-auth/src/lib.rs`（导出）
- Modify: `crates/adapters/forge-web-axum/src/contribution.rs`（`MemberRouterContribution`）
- Modify: `crates/adapters/forge-web-axum/src/lib.rs`（导出）
- Modify: `crates/compose/forge-assembly/src/contributions.rs`（第 14 字段 + `merge` + `validate` 路径互斥）
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`（挂载）
- Create: `docs/ADR/028-member-authenticated-route-class.md`
- Test: 新建 `crates/runtime/forge-auth/tests/member_principal.rs`、`crates/compose/forge-assembly/tests/member_routes.rs`

**Interfaces:**
- Produces:
  - `forge_auth::MemberPrincipal { member_id: String }`（`FromRequestParts`）
  - `forge_auth::MemberSessionResolver` trait
  - `forge_auth::MemberAuthState { resolver: Arc<dyn MemberSessionResolver> }`
  - `forge_auth::member_session_required(state: MemberAuthState) -> middleware::FromFnLayer<…>`，由宿主以 `Router::layer(…)` 应用
  - `forge_web_axum::MemberRouterContribution { router, catalog }`
  - `ModuleContributions.member_routes`

- [ ] **Step 1: 先建立全量基线**

Run: `cargo test --workspace --no-fail-fast`
Expected: 记录通过/失败集合（作为改动前基线）。

- [ ] **Step 2: 写失败的测试**
```rust
#[tokio::test]
async fn missing_bearer_returns_401();
#[tokio::test]
async fn unknown_token_returns_401();
#[tokio::test]
async fn valid_token_injects_member_principal();

#[test]
fn validate_rejects_path_in_both_public_and_member_routes();
```
- [ ] **Step 3: 运行确认失败。**
- [ ] **Step 4: 实现。** 中间件读 `Authorization: Bearer`，调 `resolver.resolve`，命中则 `req.extensions_mut().insert(principal)`；`validate()` 收集两族 `catalog.routes()` 路径求交集，非空即 `Err`。
- [ ] **Step 5: 运行确认通过**。
- [ ] **Step 6: 写 ADR-028**（回答 spec §5.3.5 的三个问题）。
- [ ] **Step 7: Commit** `feat(auth): member-authenticated route class (ADR-028)`

---

### Task 11: member 模块迁移 + kind-aware 收件地址解析

**Files:**
- Modify: `crates/modules/forge-module-member/src/auth.rs`（实现 `MemberSessionResolver`；5 条路由迁到 `member_routes`）
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`（`RecipientDirectory::lookup(&Recipient)`）
- Modify: `crates/modules/forge-module-messaging/src/channels.rs`（`KindDispatchDirectory`）
- Modify: `apps/forge-admin/server/src/host.rs`（装配 `MemberRecipientDirectory`）
- Test: `crates/modules/forge-module-member/tests/member_admin.rs`、新建 `tests/member_routes.rs`、`crates/modules/forge-module-messaging/tests/channels.rs`

**Interfaces:**
- Consumes: Task 10 的 `MemberPrincipal`、`MemberRouterContribution`
- Produces:
  - `MemberModule::resolver(&self) -> Arc<dyn MemberSessionResolver>`
  - `forge_admin_server::host::MemberRecipientDirectory`（读 `Member.email` / `Member.mobile`）
  - `KindDispatchDirectory::new(operator: Arc<dyn RecipientDirectory>, member: Arc<dyn RecipientDirectory>)`

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn member_me_requires_principal_extractor();
#[tokio::test]
async fn disabled_member_cannot_logout();          // 行为变更，见 spec §5.3.4
#[tokio::test]
async fn member_directory_resolves_email_and_mobile();
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** 5 条路由迁到 `member_routes`；`logout` 经 `MemberPrincipal`（从而校验 active）。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: Commit** `feat(member): principal-based routes and member address directory`

---

### Task 12: C 端消息中心 API

**Files:**
- Create: `crates/modules/forge-module-messaging/src/member_routes.rs`
- Modify: `crates/modules/forge-module-messaging/src/lib.rs`（贡献 `member_routes`）
- Test: 新建 `crates/modules/forge-module-messaging/tests/member_inbox.rs`

**Interfaces:**
- Consumes: Task 1（store）、Task 7（偏好）、Task 10（`MemberPrincipal`）
- Produces: 6 条路由（spec §5.4.2），全部 `MemberPrincipal` 入参

- [ ] **Step 1: 写失败的测试**
```rust
#[tokio::test]
async fn member_reads_only_own_messages_404_for_others();
#[tokio::test]
async fn unread_count_matches_handler_list();
#[tokio::test]
async fn after_seq_beyond_max_returns_empty_not_error();
#[tokio::test]
async fn setting_security_preference_deny_returns_422();
```
- [ ] **Step 2: 运行确认失败。**
- [ ] **Step 3: 实现。** 所有查询以 `Recipient { Member, principal.member_id }` 为作用域；不以请求参数接受收件人 id。
- [ ] **Step 4: 运行确认通过。**
- [ ] **Step 5: 鉴权矩阵测试**

Run: `cargo test -p forge-module-messaging --test member_inbox -- --nocapture`，并新增一个遍历 `member_routes.catalog.routes()` 断言无 token 全部 401 的用例。
Expected: 全部 401，无一例外。

- [ ] **Step 6: Commit** `feat(messaging): C-end message center API`

---

### Checkpoint: after Tasks 10–12（Phase B 结束）

- [ ] `cargo test -p forge-module-member -p forge-auth -p forge-assembly -p forge-web-axum -p forge-admin-server` 全绿
- [ ] `check-dep-edges.ps1` 通过（确认 `messaging` 未依赖 `member` impl）
- [ ] 手工 `curl` 全流程：发送码登录 → `GET /member/messages` → 标已读 → `unread-count` 归零
- [ ] 人工 review 后才进入 Phase C

---

# Phase C — 前端控制台

### Task 13: 控制台改进

**Files:**
- Modify: `apps/forge-admin/web/src/admin/modules/messaging/{campaigns,deliveries,inbox}.tsx`、`NotificationBell.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/messaging/{SuppressionsPage,CampaignPreview}.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/messaging/use-unread-count.ts`
- Modify: `apps/forge-admin/web/src/admin/query/keys.ts`
- Modify: `apps/forge-admin/web/src/admin/menu/runtime.ts`（`badgeOf` 注入点）
- Test: `apps/forge-admin/web/tests/pages/messaging-*.test.tsx`

**Interfaces:**
- Consumes: Task 1（`seq`/`after_seq`）、Task 3（`async_delivery`）、Task 5（掩码地址）、Task 9（`realtime.gap`）
- Produces: `adminQueryKeys.messaging.campaignOptions()`、`useUnreadCount()`、`toNavTree(tree, { badgeOf })`

- [ ] **Step 1: 写失败的测试**（vitest）
```tsx
it("disables send when async delivery is unavailable");
it("renders three channel previews, not one sentence");
it("polls while a campaign is queued or in fanout");
it("shows unread count in document title");
it("gates suppress delete behind messaging.suppression.manage");
it("re-mints the idempotency key after a successful send and on payload change");
```
- [ ] **Step 2: 运行确认失败。** Run: `npm test -- --run tests/pages/messaging-campaigns.test.tsx`
- [ ] **Step 3: 实现。** 抑制名单移出 campaigns 页并挂权限码；新增 `ops.messaging.suppressions` MenuSeed 并把既有 `button_seed` 从 `ops.messaging.deliveries` 迁过去（权限码不变）。
- [ ] **Step 4: 运行确认通过。** Run: `npm test -- --run tests/pages/` + `node scripts/check-admin-frontends.mjs`
- [ ] **Step 5: Commit** `feat(admin): messaging console liveness, previews and unread badge`

---

### Checkpoint: after Task 13（完成）

- [ ] 全量 `cargo test --workspace --no-fail-fast` 与基线一致或更好
- [ ] `check-standards.ps1`、`check-dep-edges.ps1`、`check-admin-frontends.mjs` 全绿
- [ ] 手工走查：排期一条 campaign → 到点自动发送 → 投递页实时进度 → 一条失败可重试 → 抑制名单页可见且受权限保护
