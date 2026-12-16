> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# C 端消息中心 + 收件人身份维度 — 设计

- 状态：已按 2026-12-11 仓库事实修订（第三版；第二版因片段号/路径/宿主 ledger 漂移与计划不对齐；第一版因重复既有 outbound 设计与 3 处致命缺陷被评审否决）
- 日期：2026-12-10（修订 2026-12-11）
- **Extends** `2026-12-10-sms-email-outbound-design.md`（下文简称 **OUT**）。OUT 拥有：模板注册表、渲染、渠道适配、合规邮件头、退订签名、同意策略（suppression / optout / quiet hours）、异步 fan-out、投递幂等与租约、失败分类与重投、能力真实性、Admin 模板 API。
- **Extends** `2026-12-10-verification-messaging-design.md`（验证码生命周期与 provider 适配）。
- **Supersedes nothing。**
- 本文只接管 OUT 明确留给"C 端 UI"的三件事（OUT §17:764-765）+ 一件事 OUT 未覆盖：**收件人身份维度**。
- 相关 ADR：**新增 ADR-029**（C 端已认证路由类）。注意 `028` 已被 `rbac-role-model` 占用。
- 前置：OUT 相关**表与机制必须已存在于当前树**（见 §3.1）；不要只看 OUT 计划 checkbox。
- 实现计划：`docs/superpowers/plans/2026-12-10-cend-message-center.md`（与本文同步修订）。

---

## 1. 意图

OUT 把出站管道修到可信之后，仍有四类空洞：

| # | 空洞 | 证据 |
|---|---|---|
| 1 | **C 端没有消息能力**。整个仓库只有 `/member/auth/*` 与 `/member/payment*` 两类会员接口，没有任何会员可读的消息面 | `member/src/auth.rs:585-613`、`payment/src/routes_member.rs:303-312` |
| 2 | **收件人身份是一维的**。收件箱 `forge_notifications.user_id`、`messaging_deliveries`、`messaging_campaign_recipients`、`messaging_optouts` 全部只认一个 id 空间；运营用户与会员用同一个字符串会互串 | `inbox.rs:13-26`、OUT §10.1:503-507、§9.3:429-438 |
| 3 | **C 端没有"默认安全"的路由类**。今天只有 `protected_routes`（admin 中间件）与 `public_routes`（无鉴权）；会员业务路由只能落在 public 树里靠 handler 手写 token | `adapters/forge-web-axum/src/contribution.rs:8-40`、`assembly/src/contributions.rs:18-19` |
| 4 | **运营控制台没有 liveness，未读数出不了铃铛** | `layout/NotificationBell.tsx`（收到任何帧只 `load()`）、菜单 badge 来自静态 DB 种子 |

OUT 的前置表落地后，这 4 条全部仍然成立——它们不在 OUT 的范围内，不是它的遗漏。

---

## 2. 目标 / 非目标 / 反目标

### 目标
1. **身份维度贯穿**：收件箱、投递、campaign 受众快照、退订表四者统一带 `recipient_kind`，同 id 字符串在两种身份下互不可见。
2. **C 端消息中心**：会员可读自己的消息、按类目筛选、标已读、看未读数、管理自己的渠道偏好。
3. **C 端路由默认安全**：新增 `member_routes` 贡献族，宿主单一挂载点，handler 只声明 `MemberPrincipal`。
4. **投递真相在读取时计算**，不以任何存储字段宣称"已送达"。
5. **运营控制台**：campaign 进度在飞时自动刷新；未读数进菜单 badge 与 `document.title`；抑制名单独立成页并受权限保护。

### 非目标（本轮不做，且**不要**在本轮重新打开）
| 项 | 归属 |
|---|---|
| 模板注册表 / 渲染 / 渠道适配 / 合规邮件头 | OUT |
| 幂等表 / fan-out / 投递租约 / 失败分类 / 重投 | OUT |
| 同意策略（suppression、optout、quiet hours） | OUT（本设计只在其后接 preference） |
| **排期**（`scheduled_at`） | OUT §17:757-758 已明确"separate plan"；本轮不重开 |
| C 端实时 WebSocket | 本轮 C 端用 `unread-count` 轮询 + 分页；`/realtime/ws` 只服务运营 |
| C 端前端应用 | 违反 `apps/forge-admin` 唯一产品宿主规则 |
| 多副本实时互通 / 会员↔运营账号映射 / payment 路由迁移 / `aud:customer` 并入 | 各自独立 |

### 反目标
- 再建第二张收件箱表。
- 任何新接口在 handler 里手写 `extract_bearer → resolve → assert_active`。
- 用存储字段表达"已送达"（第一版就是这么错的：`outcome` 在 delivery 还 `pending` 时被写成 `all_sent`）。
- 把 `member_routes` 的鉴权交给每个模块自己实现。
- 复活 `apps/forge-admin/web/src/admin/**` 或根 `packages/`。

---

## 3. 约束

### 3.1 前置与编号
- **OUT 表与机制必须先存在**。本设计的身份维度是直接修改 OUT 新建/改造的表（`messaging_deliveries`、`messaging_campaign_recipients`、`messaging_optouts`、`messaging_idempotency`）。执行前用 `\d` / `MigrationFragment::new` 做**形状存在性断言**；OUT 计划 checkbox 未全勾但表已在树内时，以树为准。若表不存在，本设计的 S1 必须停下来先补 OUT，且需重新评审。
- **模块迁移片段从 `v11` 开始**（写作时仓库已占用 fragment **1–10**；`SCHEMA_SQL_V9` 已是 campaign SMS mapping，`schema_sql_v10` 已是 templates-bootstrap）。本设计：
  - **v11** — campaigns / recipients / deliveries 的 `recipient_kind`（§5.1.1）
  - **v12** — optouts 的 `recipient_kind`（§5.1.2）
  - **v13** — `messaging_preferences`（§5.1.5 / §5.4）
  - 常量名必须是 `SCHEMA_SQL_V11` / `V12` / `V13`，**不得**复用 `SCHEMA_SQL_V9` / `schema_sql_v10`。
  - 执行前仍须重读 `lib.rs`：若 max 已 >10，新片段从 max+1 起顺延。
- **宿主迁移取执行时的最大版本 + 1**（写作时仓库到 **28**，`jobs-schedule-rebaseline-marker`，`migrations.rs`）。同 commit 更新 append-only 测试（现名 `host_ledger_is_append_only_and_ends_with_job_run_history`）：既有条目（含 23–28）冻结为「文本不变」，新迁移在末尾；**不要**再假设测试名含 `rbac_v2`。
- **新增 Contribution 族必须走 ADR**：`ModuleContributions` 是固定类型聚合（`contributions.rs:15-31`，13 字段）；加第 14 个字段需同时更新 `docs/STANDARDS.md` 的槽位表、`AGENTS.md` 的枚举、`docs/PLATFORM-CONTRACTS.md`。ADR-029 一并承担。
- **`menu_coverage` / `rbac_menu_coverage`**：每个新权限码必须有 menu/button 节点（`STANDARDS.md`）。本设计新增 `messaging.delivery.pii` 与 `messaging.preference.manage`，各需一个 `button_seed`；新增 `ops.messaging.suppressions` 一个 `MenuSeed`。
- **会员侧只认 `Authorization: Bearer`，绝不读 `forge_session` cookie**（`forge-auth/src/middleware.rs` 的 credential 提取同时认 cookie，直接复用会让 C 端状态变更暴露在 CSRF 下）。
- `check-dep-edges.ps1` 双向禁止 `forge-module-messaging` ↔ `forge-module-member`。因此**会员地址解析必须在宿主实现**，两端只共享 `forge-auth` 与 `messaging-api`。

### 3.2 仓库现状约束
- `forge_notifications` 的 6 号迁移冻结，只增列/索引。
- 前端只有 `apps/forge-admin/web`，分层 `app → layout → ui → runtime → core → modules → spec`；页面在 `src/modules/**`；TanStack Query 是唯一页面缓存。消息控制台现址：`src/modules/ops/messaging/**`；query keys：`src/core/query/keys.ts`；菜单：`src/core/menu/runtime.ts` + `src/runtime/menu-context.tsx`；铃铛：`src/layout/NotificationBell.tsx`。
- `inbox.rs` 现有 SQL 有 **10** 处裸 `user_id = $1`（以执行时 `rg` 为准），加身份维度后必须清零——门禁是 **0 命中**，不以历史「9 处」为上限。

---

## 4. 与 OUT 的分工（防止再次重复造）

| 能力 | 由谁提供 | 本设计做什么 |
|---|---|---|
| 收件箱行写入与去重 | OUT §10.2（确定性 id + `ON CONFLICT (id) DO NOTHING`） | **只把 `recipient_kind` 并入哈希输入**，其余不动 |
| 投递行幂等 | OUT §10.1 `UNIQUE (campaign_id, user_id, channel) WHERE campaign_id IS NOT NULL` | **把 `recipient_kind` 加进唯一键** |
| 受众快照 | OUT §10.1 `messaging_campaign_recipients(campaign_id, user_id)` | **PK 加 `recipient_kind`** |
| 退订 | OUT §9.3 `messaging_optouts(user_id, channel)` | **PK 加 `recipient_kind`** |
| 幂等 claim | OUT §11 `ClaimOutcome::{New, Replay{subject_id}, Conflict}` | 不重复实现；`notify_recipient` 复用同一 store |
| 重投 / 收敛 | OUT §10.4（60s，`fanout_attempts` 上限 20，`unique_key`） | 不重复实现 |
| 未读数 / 分类计数 | 本设计新增（OUT 无 C 端读取面） | `InboxStore::unread_counts` |
| 类目偏好 | 本设计新增 | `messaging_preferences` + 决策序接在 optout 之后 |
| 进度 | 本设计**读取时计算**（OUT 只在 fan-out 完成时置 `sent`） | `progress` 由 delivery 聚合，不落库 |

---

## 5. 设计

### 5.1 身份维度贯穿

#### 5.1.1 模块片段 `v11`（campaigns/recipients/deliveries）
常量名：`SCHEMA_SQL_V11`（勿与既有 `SCHEMA_SQL_V9` SMS mapping 混淆）。

```sql
ALTER TABLE messaging_campaigns
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE messaging_campaign_recipients
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE messaging_campaign_recipients
    DROP CONSTRAINT IF EXISTS messaging_campaign_recipients_pkey;
ALTER TABLE messaging_campaign_recipients
    ADD PRIMARY KEY (campaign_id, recipient_kind, user_id);

ALTER TABLE messaging_deliveries
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
DROP INDEX IF EXISTS messaging_deliveries_scope_idx;
CREATE UNIQUE INDEX messaging_deliveries_scope_idx
    ON messaging_deliveries (campaign_id, recipient_kind, user_id, channel)
    WHERE campaign_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS messaging_deliveries_kind_status_idx
    ON messaging_deliveries (recipient_kind, campaign_id, status);
```

#### 5.1.2 模块片段 `v12`（退订）
常量名：`SCHEMA_SQL_V12`。

```sql
ALTER TABLE messaging_optouts ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE messaging_optouts DROP CONSTRAINT IF EXISTS messaging_optouts_pkey;
ALTER TABLE messaging_optouts ADD PRIMARY KEY (recipient_kind, user_id, channel);
```

#### 5.1.3 收件箱（宿主表）— 宿主迁移（版本 = 执行时 max + 1；写作时预期 29）
```sql
-- 顺序不可调换：SEQUENCE 必须早于 nextval
ALTER TABLE forge_notifications
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE forge_notifications ADD COLUMN IF NOT EXISTS seq BIGINT;
CREATE SEQUENCE IF NOT EXISTS forge_notifications_seq;
ALTER TABLE forge_notifications ALTER COLUMN seq SET DEFAULT nextval('forge_notifications_seq');

DO $$
DECLARE r RECORD;
BEGIN
    FOR r IN SELECT id FROM forge_notifications WHERE seq IS NULL
             ORDER BY created_at, id LOOP
        UPDATE forge_notifications SET seq = nextval('forge_notifications_seq') WHERE id = r.id;
    END LOOP;
END $$;

ALTER TABLE forge_notifications ALTER COLUMN seq SET NOT NULL;
CREATE INDEX IF NOT EXISTS forge_notifications_recipient_seq_idx
    ON forge_notifications (recipient_kind, user_id, seq);
CREATE INDEX IF NOT EXISTS forge_notifications_recipient_unread_idx
    ON forge_notifications (recipient_kind, user_id, read_at, created_at DESC);
```
> **不加** `(recipient_kind, user_id, campaign_id)` 唯一索引。理由：OUT 已经用**确定性行 id** 做幂等，加第二个唯一键会产生两套去重语义；而 `NOTIFY` 路径没有 `campaign_id`，那个索引对它无效——这正是第一版被驳回的原因。本设计把 `recipient_kind` 并入 OUT 的哈希输入即可：
> `sha256("campaign\0{kind}\0{campaign_id}\0{recipient_id}")`。

#### 5.1.4 存储层
`InboxStore` 全部方法把 `user_id: &str` 换成 `&Recipient`；**每条 SQL 的 WHERE 必须同时含 `recipient_kind` 与 `user_id`**（`rg "user_id = \$1" …/inbox.rs` → **0 命中**）。

```rust
// forge-module-messaging-api
pub enum RecipientKind { Operator, Member }
pub struct Recipient { pub kind: RecipientKind, pub id: String }
```

#### 5.1.5 模块片段 `v13`（偏好）
常量名：`SCHEMA_SQL_V13`。与 OUT optout **分表**，不合并。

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

决策顺序（fan-out / deliver 前）：`suppression → optout(marketing) → preference(category, channel) → template`。  
`security` / `system` 设 `denied` → **422**。

---

### 5.2 `seq` 游标与 gap 补投

- 收件箱行带 `seq`；`InboxStore::list_since(&Recipient, after_seq: Option<i64>, limit) -> Vec<InboxRecord>`。
- `GET /admin/messaging/inbox?after_seq=` 返回 `seq ASC` 的增量；`seq` **严格单调**由 `SEQUENCE` 保证，回填按 `created_at, id` 赋号（§5.1.3 的 `DO` 块）。
- WS 帧 `{"type":"realtime.gap","after_seq":<last_sent>}` 由宿主在 `broadcast::Lagged` 时发出（改动点在 `apps/forge-admin/server/src/http/realtime.rs`，约 L91，不在 `hub.rs`）。
- 客户端收到 gap 后先 `GET …?after_seq=` 补齐再接实时。**运营侧与 C 端共用同一协议**；C 端本轮不接 WS，只用 `unread-count` 轮询 + 分页。

---

### 5.3 `member_routes` 已认证路由类（ADR-029）

#### 5.3.1 `forge-auth` 新增
```rust
pub struct MemberPrincipal {
    pub member_id: String,
    pub test_only: bool,      // 必须传播：支付桥接已拒绝 test_only
}

pub trait MemberSessionResolver: Send + Sync {
    /// 只接受 `Authorization: Bearer <token>`；实现方**不得**回落到 cookie。
    fn resolve<'a>(&'a self, token: &'a str)
        -> Pin<Box<dyn Future<Output = Result<Option<MemberPrincipal>, AuthError>> + Send + 'a>>;
}

pub fn member_session_required(state: MemberAuthState) -> middleware::FromFnLayer<…>;
```
- 中间件解析 Bearer → `resolver.resolve` → **成功才** `extensions.insert(principal)`；失败一律 **401 空体**（不区分 token 形态，避免探测）。
- `MemberPrincipal: FromRequestParts` **只从 `extensions` 取**，缺失即 401；不重复解析 token（保证中间件与 extractor 是同一对象）。

#### 5.3.2 贡献族
```rust
// forge-web-axum
pub struct MemberRouterContribution { pub router: Router, pub catalog: RouteCatalog }
// forge-assembly：13 → 14 字段，merge() 与 validate() 同步
pub member_routes: MemberRouterContribution,
```
`validate()` 新增规则（比第一版更强）：
- 路径**先归一化**（所有 `{…}` 段统一成 `{}`）再比较，且覆盖 **public / protected / member 三族两两**交集，非空即启动失败。
- 归一化后 `/a/{x}` 与 `/a/{y}` 必须判为冲突。

`member_routes.catalog` 必须并入宿主总 catalog 再 `build_checked`，让 OpenAPI 成为第二道互斥防线。

#### 5.3.3 宿主装配
`wiring/route_mount.rs`：`member_routes` 独立挂载，套 `member_session_required`，并套**自己的 rate limit**（`public` 的 `RateLimitConfig::new(120,60)` 只覆盖 public 树）。`unread-count` 按 `member_id` 计键。

#### 5.3.4 member 模块迁移
- 实现 `MemberSessionResolver`（包 `SharedMembers::resolve_session` + `assert_member_active`，填充 `test_only`）。
- **4** 条迁到 `member_routes`：`/member/auth/{me,profile,verification/bind,logout}`，删 4 份手写 bearer 解析。
  > **行为变更**：`logout` 今天不校验 active，迁移后被禁用的会员无法再撤销自己的 token。写 CHANGELOG + 测试。
- `/member/auth/verification/{send,login}`、`wechat/*/login`、`oauth/*` 留在 `public_routes`。

---

### 5.4 C 端消息中心 API

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/member/messages` | `{ data, total, unread, categories[] }`；`cursor`（`seq` 游标）、`category`、`unread_only`、`q` |
| GET | `/member/messages/{id}` | **单条带谓词查询**（`id = $1 AND recipient_kind = 'member' AND user_id = $2`），查不到即 404 —— 一次往返，不存在"先判存在再判归属"的时序差异 |
| POST | `/member/messages/read` | `{ ids: [] }` |
| POST | `/member/messages/read-all` | |
| GET | `/member/messages/unread-count` | 角标；按 `member_id` 限流 |
| GET/PUT | `/member/messaging/preferences` | `(category, channel) → allowed\|denied`；`security`/`system` 设 deny → 422 |

`test_only` 会员：只可读 `system`/`security` 类目，且 `MemberRecipientDirectory` 对其返回 `None`（投递视为 `unreachable`），避免真实地址被用于测试身份。

**偏好与 OUT 的 optout 关系**：OUT 的 optout 是 `(user_id, channel)` 级、只拦 marketing。本设计新增**类目级** `messaging_preferences`（§5.1.5），决策顺序见上。两者不合并：optout 是合规退订（有法律含义），preference 是产品偏好。

---

### 5.5 运营控制台

| 改动 | 关键约束 |
|---|---|
| 进度改为**读取时计算**：`GET /admin/messaging/campaigns/{id}` 返回 `progress { pending, sending, sent, failed, skipped, uncertain }` 与派生 `truth: accepted \| partial \| in_flight \| failed` | **禁止**新增 `outcome` 列或任何持久化断言（第一版的致命错误） |
| campaign/delivery 列表在 `queued\|sending` 时轮询 | 必须走 TanStack `refetchInterval`，不新增第二套缓存；页面在 `src/modules/ops/messaging/**` |
| 未读数进菜单 badge + `document.title` | `useUnreadCount()` = `useQuery({ queryKey: adminQueryKeys.messaging.unreadCount(...), refetchInterval })`；`toNavTree` **保持纯函数**，在现有签名 `(nodes, locale, isKnown?)` 上增加可选 `badgeOf`（或等价 options），由 `menu-context` 注入 unread；禁止发明第二套菜单缓存 |
| 抑制名单独立成页 | 新 `MenuSeed ops.messaging.suppressions` + `src/modules/ops/messaging/suppressions/`；既有 `button_seed` 从 deliveries 迁入（权限码不变） |
| 投递地址脱敏 | 默认掩码；`include_address=1` 需 `messaging.delivery.pii`，该码配 `button_seed`；CSV 表头列出被脱敏的列名集合，`error` 列一并脱敏；CHANGELOG |
| 日志侧 PII | `LogEmailTransport`/`LogSmsTransport` 打掩码地址（若 OUT 已掩码则只做回归） |
| 铃铛 gap | `src/layout/NotificationBell.tsx`：收到 `realtime.gap` 后先 `GET inbox?after_seq=` 再接实时 |

---

## 6. 迁移与兼容

| 变更 | 兼容性 |
|---|---|
| `recipient_kind` 加到 4 张既有表 + 新建 `messaging_preferences` | 既有表只增列 + `DEFAULT 'operator'`，存量语义不变 |
| `messaging_campaign_recipients` / `messaging_optouts` 换主键 | 需在同一迁移内 `DROP CONSTRAINT` + `ADD PRIMARY KEY`；表为空或小表时才安全，执行前确认行数 |
| 投递唯一索引重建 | `DROP INDEX` + `CREATE`，执行期短暂无唯一约束；须在单事务内 |
| `GET /deliveries` 地址脱敏 | **行为破坏**；`include_address=1` 逃逸口 + 新权限码；CHANGELOG |
| `member_*` 路由迁到新族 | 路径不变，行为在 `logout` 上变更（禁用会员被拒）；CHANGELOG |
| `ModuleContributions` 13 → 14 | `..Default::default()` 用法不变；`merge`/`validate` 必须同步；全量 `contribute()` 编译面要验证 |

---

## 7. 验证

**机械门禁**
```powershell
cargo test -p forge-module-messaging -p forge-module-messaging-api
cargo test -p forge-module-member -p forge-auth -p forge-assembly -p forge-web-axum -p forge-admin-server
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
pnpm --filter forge-admin-web run check:layers
```

**行为断言（每条都有归属任务；见 plan Spec 覆盖对照）**
1. 同 id 字符串在 operator 与 member 身份下，`page`/`unread_counts`/`mark_read`/`mark_all_read`/`delete`/`clear_read` **六个**入口全部隔离（不只 `page`）。
2. `seq` 回填后无 `NULL`；`list_since(after_seq)` 返回序列严格递增且首个 `> after_seq`（无缺口）。
3. WS `Lagged` → 发 `realtime.gap`；带 `after_seq` 补齐后无缺口。
4. 路径归一化：`/a/{x}` 与 `/a/{y}` 分属 public/member → **启动失败**；`protected` 与 `member` 同名路径 → 启动失败。
5. 遍历 `member_routes.catalog.routes()`，无 token 一律 401（POST/PUT 无 body 也 401，因为中间件在 extractor 之外）。
6. `test_only` 会员不可读 `announce` 类目；其地址解析返回 `None`。
7. 会员 A 读会员 B 的消息 → 404，且与"消息不存在"耗时无差异。
8. `security` 类目设 deny → 422；`announce` + `in_app` deny → 不再产生该会员的收件箱行。
9. 无 `pii` 权限 → `address` 与 `error` 均掩码，CSV 表头列出脱敏列名；**有权限 → 明文**（正反两向都要断言）。
10. 进度在 delivery 仍 `pending` 时显示 `in_flight`，**不是** `accepted`（第一版致命缺陷的回归测试）。
11. 并发：`tokio::join!` 两个 `MessagingService` 实例 + **PG store**（Memory store 的 Mutex 会串行化，测不到）同 key 双发 → 一个主体。
12. `v11`/`v12`/`v13` 片段在空库与已有数据两种库上都能跑通且可重复执行。

---

## 8. 分片

| 片 | 内容 | 依赖 |
|---|---|---|
| S1 | 身份维度贯穿（v11/v12 + 宿主迁移 + `InboxStore` 类型化 + 裸谓词清零） | OUT 表存在 |
| S1b | `messaging_preferences`（v13）+ consent 决策序接线 | S1 |
| S2 | `seq` 游标 + `after_seq` + `realtime.gap` | S1 |
| S3 | `member_routes` 路由类 + ADR-029 + validate 归一化 + rate limit + OpenAPI | S1（仅 `Recipient` 类型） |
| S4 | member 模块迁移（resolver + **4** 路由） | S3 |
| S5 | C 端消息中心 API + 偏好 API + 宿主 `MemberRecipientDirectory` | S1,S1b,S3,S4 |
| S6 | 投递真相（读取时计算的 `progress`/`truth`）与投递脱敏、新权限码 | S1 |
| S7 | 运营控制台（liveness、badge、抑制页独立化） | S2,S6 |

S2 与 S3 可并行；S6 与 S5 可并行；S1b 可与 S2/S3 并行；S7 在 S6 之后。

---

## 9. 风险

| 风险 | 缓解 |
|---|---|
| OUT 表缺失或形状不符 | §3.1 硬前置；执行前 `\d` + 读 `lib.rs` / `migrations.rs` |
| 误复用 `SCHEMA_SQL_V9` 覆盖 SMS mapping | 强制 `V11`/`V12`/`V13` 新常量；注册表 grep 确认 9/10 仍指向原片段 |
| 换主键在非空表上锁表 | 执行前 `SELECT count(*)`；大表则改为加列 + 新建唯一索引 + 切换主键分三步 |
| `ModuleContributions` 加字段编译面广 | 先跑全量 `cargo test --workspace --no-fail-fast` 建基线 |
| 归一化互斥规则误伤既有路由 | 先在空规则下跑一次，收集既有路径集合，确认无既有冲突再启用 |
| `toNavTree` 签名改坏菜单 | 只加可选参数；`menu-context` + vitest 覆盖 |
| 会员路由绕过中间件 | 单一挂载点 + 归一化互斥 + 全 catalog 401 矩阵 + OpenAPI `build_checked` 四道 |
| 多副本 realtime 仍退化 | 启动检测：多副本 + 进程内 hub → WARN + 指标 |

---

## 10. 留给实现者的判断

- C 端分页上限（默认 20 / 最大 100）。
- 掩码形态（`a***@b.com` vs `***@b.com`）。
- `useUnreadCount()` 的 `refetchInterval`（30s 起步）。
- `member_session_required` 的具体 `FromFnLayer` 形态。
- 会员路由 rate limit 的分档数值。

---

## 11. 明确不做（Not Doing）

- 微信订阅/模板消息（`Channel` 扩展位留给后续）。
- 排期（OUT §17 已判给独立 plan）。
- C 端实时 WS。
- C 端前端应用。
- 多副本实时互通。
- 消息全文检索、`tenant_id`。
- 会员 ↔ 运营账号映射。
- payment `routes_member.rs` 迁移、`aud:customer` 并入。
- 模板 / 幂等 / fan-out / 重投的重新实现。

---

## 12. 证据索引

| 结论 | 证据 |
|---|---|
| C 端只有 auth + payment | `member/src/auth.rs:585-613`、`payment/src/routes_member.rs:303-312` |
| 收件箱一维身份 | `inbox.rs` 结构体与裸 `user_id = $1`（执行时约 10 处） |
| 路由只有两族 | `adapters/forge-web-axum/src/contribution.rs` |
| 贡献聚合 13 字段 | `assembly/src/contributions.rs:15-31` |
| ADR-028 已占用 | `docs/ADR/028-rbac-role-model.md` |
| 模块片段已到 10 | `messaging/src/lib.rs` `MigrationFragment::new(1..=10, …)`；V9=SMS mapping |
| 宿主迁移当前到 28 | `migrations.rs` 末条 `jobs-schedule-rebaseline-marker` |
| append-only 测试现名 | `host_ledger_is_append_only_and_ends_with_job_run_history` |
| 前端消息页路径 | `apps/forge-admin/web/src/modules/ops/messaging/**` |
| query keys / 菜单 / 铃铛 | `src/core/query/keys.ts`、`src/core/menu/runtime.ts`、`src/layout/NotificationBell.tsx` |
| OUT 的投递唯一键 / 确定性 inbox id / 快照 | OUT §10.1 / §10.2 |
| OUT 把偏好中心留给 C 端 | OUT §17 |
| OUT 把排期留给独立 plan | OUT §17 |
| `test_only` 已有拒绝先例 | `host.rs` 支付桥接 |
| cookie 也会被当作 session 凭据 | `forge-auth/src/middleware.rs` |
| 依赖边禁 messaging↔member 双向 | `check-dep-edges.ps1` |
| menu_coverage 要求每个码有节点 | `STANDARDS.md` |
| WS `Lagged` 在宿主 | `apps/forge-admin/server/src/http/realtime.rs` ≈ L91 |
| 日志侧 PII | `messaging/src/channels.rs` |
