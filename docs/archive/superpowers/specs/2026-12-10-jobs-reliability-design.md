> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Jobs 可靠性设计（Execution Safety & Operability）

**Status:** Reviewed 2026-12-10 — design resolutions applied; implementation pending
**Date:** 2026-12-10
**Owner:** Task / Jobs Runtime
**Depends on:** ADR-011, ADR-017, ADR-018, ADR-021, ADR-025
**Review basis:** 2026-12-10 jobs audit（本文件第 1 节）

## 1. 审查结论与目标

当前 Forge 的 job 底座已经具备：Postgres `FOR UPDATE SKIP LOCKED`、lease +
heartbeat、retry/dead-letter、`unique_key`、actor 快照、cron + IANA 时区。
2026-12-10 的审查同时确认并已修复四个 P0：默认 options 清空 `unique_key`
（支付幂等失效）、handler panic 杀死 worker、scheduler 静默停摆/claim 丢失、
schedule 创建越权。

仍未解决、且决定“任务是否真正可靠”的是：

1. **调度语义**：按分钟 `matches_at` + fire ledger 会漏跑、无法补偿；
   多副本依赖一次性 claim 表，enqueue 与 claim 不在同一事务；ledger 无界增长。
2. **崩溃投递**：process crash 不增加 `attempt`，毒丸任务可无限重投；
   过期 worker 仍可 `complete/abandon` 新 claim（缺少 fencing token）。
3. **运营可见性**：只有内存 `recent`、计数与死信；没有按状态/时间的运行历史，
   无法回答“这次执行为什么失败、耗时多少、由哪个 worker 执行”。
4. **事务性入队**：业务写与 enqueue 分离；关键结算可能“业务已提交、任务未入队”。

本设计给出目标语义、数据模型、契约与迁移路径；实现拆为三个独立 plan：

- **Plan A（本阶段）**：Execution Safety — durable `next_fire_at` scheduler、
  delivery counter、lease token/fencing、max deliveries → DLQ。
- **Plan B**：Operability — job run history、Admin 列表/详情、backlog/oldest
  metrics、retention。
- **Plan C**：Transactional Enqueue — 复用 `forge_events` outbox，把关键
  enqueue 与业务写纳入同一事务。

Plan A 必须先落地：它改变 queue/worker/schedule 的核心契约，Plan B/C 依赖其
claim、run 与 schedule 记录。

### 1.1 审查后的设计决议（2026-12-10）

对 spec/Plan A 的二次审查确认了以下决议；实现不得回退到旧语义：

1. **`unique_key` 采用 active 作用域**（`pending` 或 `running`）。理由：
   payment/schedule 的“运行中重复”正是幂等要防止的窗口；pending-only 还会让
   `abandon(retry=true)` 与已存在的 pending 行在唯一索引上冲突。迁移前先
   fail-closed 检查 active 重复，升级文档明示 breaking change。
2. **推进下一次调度必须用 `next_after(now + 60)`**，不能用 `next_after(now)`；
   后者是 at-or-after，会在当前分钟再次命中。
3. **过期 running 必须可 reclaim**：迁移把 `locked_until <= NOW()` 的 running
   重置为 pending；claim 候选同时包含 `pending` 与过期 `running`。
4. **heartbeat 区分 lease lost 与 transient**：仅 `LeaseLost` 立即中止；
   transient 错误在 lease 截止前重试。
5. **`mark_fired`/`release_due` 必须校验未过期 lease**，防止 stale claim
   推进另一个副本刚认领的 schedule。
6. **enqueue 重置 `deliveries=0`**；`ON CONFLICT (id)` 不得覆盖活跃 claim。

## 2. 目标与非目标

### 2.1 目标

1. 任务执行保持 **at-least-once**，并把并发重复执行限制在“lease 过期后的
   重新投递”这一唯一来源。
2. 任何一次投递都可枚举、可封顶、可进死信；process crash 不会造成无限重投。
3. 调度的 `next_run` 持久化；进程停机/延迟后可补偿一次，不丢整个周期。
4. 多副本调度同一 `(schedule, fire_time)` 最多投递一次（在正常与崩溃恢复路径下
   均成立，唯一例外见 §7.4 的窗口说明）。
5. 所有状态变更使用 claim token fencing；过期 worker 的 `complete/abandon/renew`
   必须返回 `LeaseLost`，不能覆盖新 claim。
6. Admin 的 next-run 直接读持久化值，不再做 7 天暴力搜索。

### 2.2 非目标

- 不引入 Redis/RabbitMQ/Kafka；Postgres 仍是唯一权威。
- 不实现 exactly-once 业务副作用；handler 必须幂等，这是既有契约。
- 不嵌入 Temporal History，不引入 workflow 引擎。
- 不在本阶段实现多租户公平调度、任务优先级配额、LISTEN/NOTIFY 唤醒。
- 不在本阶段删除 `forge_jobs` 行保留策略（成功即删仍保留）；运行历史由
  Plan B 的独立表承载。

## 3. 语义与不变量

| 名称 | 定义 |
|---|---|
| **attempt** | 已发生的失败次数；用于重试退避与 `max_attempts`。panic/timeout/lease-lost 按失败处理。 |
| **delivery** | 一次成功 claim（worker 获得 lease）的累计次数；用于崩溃毒丸封顶。 |
| **claim** | `{ job_id, lease_token }`；worker 在本次投递内必须携带它完成 renew/complete/abandon。 |
| **run** | 一次 delivery 的持久记录；Plan B 落表。 |

不变量：

1. `delivery` 在 claim 时原子 +1；同一次 delivery 内不会再次 +1。
2. `delivery > max_deliveries` 的任务在 handler 执行前进入死信，错误为
   `max deliveries exceeded`；死信写入与 queue 行删除必须同事务。
3. 同一时刻一个 job 最多有一个有效 claim；claim 以 `lease_token` 判定。
4. `complete/abandon/renew` 只对当前 token 生效；0 行受影响 → `LeaseLost`。
5. 调度 `next_fire_at` 只在 enqueue 成功（或幂等去重确认）后推进；失败不推进。
6. `unique_key` 的作用域是 **active job**（`pending` 或 `running`），不是仅
   pending。同一 key 在旧 job 完成/进死信前不得再入队；调度 enqueue 使用
   确定性 `unique_key = schedule:{id}:{fire_at_unix}`。
7. 任何状态变更不依赖进程内存作为权威；内存只做缓存/测试适配。
8. enqueue 永远把 `deliveries` 重置为 0；调用方不能伪造投递次数。
9. `EnqueueOptions::dedupe_running` 仅为源码兼容保留；active unique key 始终
   拒绝第二个 pending/running job，返回 `AlreadyPending`。调用方不得再依赖
   “false 允许运行中重复”的旧行为。

## 4. 目标架构

```text
 business / admin / scheduler
            │ enqueue (unique_key, priority, available_at)
            ▼
   ┌──────────────────────┐        claim (SKIP LOCKED, token, delivery+1)
   │  PgJobQueue          │◄──────────────────────────────────────────┐
   │  forge_jobs          │                                           │
   └─────────┬────────────┘                                           │
             │ ClaimedJob { envelope, claim }                          │
             ▼                                                         │
   JobWorker ── heartbeat(renew token) ── handler ── complete/abandon ─┘
             │
             └─ run record (Plan B)

   PgScheduleStore
     forge_job_schedules(next_fire_at, leased_until, lease_token)
       │ claim_due(now) -> DueSchedule
       ▼
   scheduler tick ── enqueue(unique_key) ── mark_fired(next_fire_at) / release
```

## 5. 数据模型

### 5.1 `forge_jobs`（追加列，兼容旧行）

| 列 | 类型 | 语义 |
|---|---|---|
| `deliveries` | `INT NOT NULL DEFAULT 0` | claim 次数 |
| `lease_token` | `TEXT` | 当前 claim 的 fencing token |
| `schedule_id` | `TEXT` | 调度来源（可空，用于筛选/审计） |
| `last_error` | `TEXT` | 最近失败原因（成功/重试后保留到覆盖） |
| `last_failed_at` | `TIMESTAMPTZ` | 最近失败时间 |

`status` 从“恒为 pending”改为真实状态：`pending` / `running`。

索引：

```sql
CREATE INDEX forge_jobs_claim_idx
  ON forge_jobs (priority DESC, available_at, created_at)
  WHERE status = 'pending';

CREATE UNIQUE INDEX forge_jobs_unique_pending_idx
  ON forge_jobs (unique_key)
  WHERE status IN ('pending', 'running') AND unique_key IS NOT NULL;
```

实际迁移顺序是：先执行下面的重复检查，再 DROP/CREATE 索引。必须 fail
closed 地检查重复 pending key；不得静默删除业务行：

```sql
DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM forge_jobs
    WHERE status IN ('pending', 'running') AND unique_key IS NOT NULL
    GROUP BY unique_key HAVING COUNT(*) > 1
  ) THEN
    RAISE EXCEPTION 'duplicate pending unique_key; resolve before migration 25';
  END IF;
END $$;
```

迁移时必须：

```sql
UPDATE forge_jobs SET status = 'running' WHERE locked_until > NOW();
UPDATE forge_jobs
SET status = 'pending', locked_until = NULL, lease_token = NULL
WHERE status = 'running' AND (locked_until IS NULL OR locked_until <= NOW());
```

旧 `forge_jobs_unique_pending_idx` 的 `locked_until IS NULL` 条件删除；active
状态（pending/running）共同占用唯一键。

### 5.2 `forge_job_schedules`

| 列 | 类型 | 语义 |
|---|---|---|
| `next_fire_at` | `TIMESTAMPTZ NOT NULL` | 下一次应触发时间（UTC） |
| `leased_until` | `TIMESTAMPTZ` | 调度 claim 租约 |
| `lease_token` | `TEXT` | 调度 claim token |
| `last_fire_at` | `TIMESTAMPTZ` | 最近成功 enqueue 的时间 |
| `last_error` | `TEXT` | 最近 enqueue/claim 失败原因 |
| `last_error_at` | `TIMESTAMPTZ` | 错误时间 |
| `misfire_policy` | `TEXT NOT NULL DEFAULT 'catch_up_once'` | `catch_up_once` / `skip` |

索引：`CREATE INDEX forge_job_schedules_due_idx ON forge_job_schedules (next_fire_at) WHERE enabled;`

`forge_job_schedule_fires` 在 Plan A 删除；历史行不迁移。

### 5.3 `forge_jobs_dead`（追加）

| 列 | 类型 |
|---|---|
| `deliveries` | `INT NOT NULL DEFAULT 0` |
| `enqueued_at` | `TIMESTAMPTZ` |
| `failed_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()`（已存在） |

### 5.4 `forge_job_runs`（Plan B）

`id TEXT PRIMARY KEY`（delivery id）、`job_id`、`name`、`attempt`、`delivery`、
`worker_id`、`status`（`running|succeeded|failed|cancelled|dead|lease_lost`）、
`scheduled_for`、`started_at`、`finished_at`、`duration_ms`、`error`、`trace_id`、
`schedule_id`。索引：`(job_id)`、`(status, started_at)`、`(finished_at)`。

## 6. 契约变化

### 6.1 `forge-jobs`

```rust
pub struct Claim {
    pub job_id: String,
    pub lease_token: String,
}

pub struct ClaimedJob {
    pub envelope: JobEnvelope,
    pub claim: Claim,
    pub deliveries: u32,
}

pub struct JobEnvelope {
    // existing fields...
    pub deliveries: u32,          // 默认 0，claim 后为实际投递次数
    pub schedule_id: Option<String>,
}

pub enum JobOutcome {
    Succeeded,
    Failed { message: String },
    DeadLettered { message: String },
    Cancelled,
    LeaseLost,
    Denied { reason: &'static str },
}

pub struct JobDefinition {
    pub max_attempts: u32,
    pub max_deliveries: Option<u32>,
    pub timeout: Option<Duration>,
    // ...
}
```

`max_deliveries` 未显式设置时，`effective_max_deliveries()` 返回
`max_attempts.saturating_add(2).max(2)`；builder `max_deliveries(n)` 可覆盖。
`JobQueue`：

```rust
fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>>;
fn renew<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()>;
fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()>;
fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str)
    -> JobQueueFuture<'a, ()>;
```

`JobError` 增加 `LeaseLost`。`LeaseLost` 不得被上层吞掉：worker 记录
`JobOutcome::LeaseLost`，不写成功。

### 6.2 `forge-module-task`

`ScheduleSpec` / `MisfirePolicy` 定义在 `forge-jobs/src/schedule.rs`（当前已经是
跨 crate 的调度契约）；`forge-module-task` 只拥有 `ScheduleStore` 与 HTTP。

```rust
pub enum MisfirePolicy { CatchUpOnce, Skip }

pub struct ScheduleSpec {
    // existing id/job/cron/payload/enabled/timezone
    pub priority: i32,
    pub misfire_policy: MisfirePolicy,
    pub next_fire_at_unix: Option<u64>,
    pub last_fire_at_unix: Option<u64>,
    pub last_error: Option<String>,
}

pub struct DueSchedule {
    pub spec: ScheduleSpec,
    pub fire_at_unix: u64,
    pub lease_token: String,
}

pub trait ScheduleStore {
    fn list(...);
    fn get(...);
    fn save(...);            // 不存在时计算 next_fire_at；cron/tz/enabled 变更时重置
    fn delete(...);
    fn claim_due(&self, now: u64, limit: usize) -> ScheduleFuture<'_, Vec<DueSchedule>>;
    fn mark_fired(
        &self, schedule_id: &str, lease_token: &str,
        fire_at_unix: u64, next_fire_at_unix: u64,
    ) -> ScheduleFuture<'_, ()>;
    fn release_due(&self, schedule_id: &str, lease_token: &str) -> ScheduleFuture<'_, ()>;
    fn record_error(&self, schedule_id: &str, message: &str) -> ScheduleFuture<'_, ()>;
}
```

`ScheduleResult<T> = Result<T, String>` 保持不变；stale token 返回
`Err("lease_lost")`，由 runtime 转成 scheduler failure。
`mark_fired` 还必须校验 `leased_until > NOW()`，防止一个已过期 claim 把
另一个副本刚认领的 schedule 推进。

`try_claim_fire/release_fire/prune_fires` 删除。

## 7. 调度算法

### 7.1 Claim

每 15s 一次；每个副本最多 claim 50 条：

```sql
WITH due AS (
  SELECT id
  FROM forge_job_schedules
  WHERE enabled
    AND next_fire_at <= $now
    AND (leased_until IS NULL OR leased_until < $now)
  ORDER BY next_fire_at
  FOR UPDATE SKIP LOCKED
  LIMIT $limit
)
UPDATE forge_job_schedules s
SET leased_until = $now + interval '60 seconds',
    lease_token = $token,
    last_error = NULL,
    last_error_at = NULL
FROM due
WHERE s.id = due.id
RETURNING s.id, s.job, s.cron, s.payload, s.timezone, s.misfire_policy,
          s.next_fire_at, s.lease_token;
```

### 7.2 Fire

对每个 `DueSchedule`：

1. 计算 `fire_at_unix`（`next_fire_at` 的 Unix 秒）与
   `next_fire_at_unix = spec.next_after(now.saturating_add(60), 366*24*60)`，
   保证严格 `> now`（`next_after` 本身是“at or after”，直接用 `now` 会在
   当前分钟再次命中）。
2. enqueue：
   ```rust
   let mut envelope = JobEnvelope::new(spec.job.clone(), spec.payload.clone());
   envelope.schedule_id = Some(spec.id.clone());
   let options = EnqueueOptions::new()
       .unique_key(format!("schedule:{}:{}", spec.id, fire_at_unix))
       .dedupe_running()
       .priority(spec.priority);
   queue.enqueue_with(envelope, options)
   ```
3. 成功（`Enqueued` 或 `AlreadyPending`）→ `mark_fired(...)`。
4. 失败 → `release_due(...)` + `record_error(...)`；下一 tick 重试。
5. cron/timezone 无法计算下一次时，先用 `mark_fired(fire_at, now+60)` 把下一次
   推迟一分钟，再 `record_error`（`mark_fired` 会清空 error），避免每 15s
   热循环重试同一坏配置。

### 7.3 Catch-up / misfire

- `catch_up_once`（默认）：无论 overdue 多久，只按 `fire_at` 触发一次；随后
  `next_fire_at` 取 `next_after(now + 60)`，不补发中间所有分钟。
- `skip`：若 `now - fire_at > 60s`，不 enqueue，只推进 `next_fire_at` 并记录
  `last_error = "misfire skipped"`。
- 进程重启后的第一个 tick 即执行上述逻辑，因此停机不会丢整个周期。

### 7.4 多副本与崩溃窗口

- `leased_until` + `lease_token` 保证同一时刻只有一个副本处理一个 schedule。
- enqueue 使用确定性 unique key；若 enqueue 成功后进程崩溃、`mark_fired` 前
  另一副本重试，`AlreadyPending` 使重复 enqueue 不产生第二个 pending job。
- 仍存在一个极窄窗口：enqueue 成功、job 很快完成并被删除、`mark_fired` 前
  崩溃，重试会再次 enqueue。这是 at-least-once 调度的可接受窗口；handler 必须
  幂等。Plan C 的 outbox 原子化可消除该窗口。

## 8. 执行、租约与投递

### 8.1 Claim

`dequeue` 必须在一个语句/事务内完成：

```sql
WITH candidate AS (
  SELECT id FROM forge_jobs
  WHERE (status = 'pending' AND available_at <= NOW())
     OR (status = 'running' AND locked_until < NOW())
  ORDER BY priority DESC, available_at, created_at
  FOR UPDATE SKIP LOCKED
  LIMIT 1
)
UPDATE forge_jobs j
SET status = 'running',
    locked_until = NOW() + $lease,
    lease_token = $token,
    deliveries = deliveries + 1
FROM candidate
WHERE j.id = candidate.id
RETURNING j.*;
```

`locked_until` 继续作为 lease 截止时间；`lease_token` 作为 fencing token。

### 8.2 Heartbeat

- 每 `lease/2` 调 `renew(claim)`。`JobError::LeaseLost`（token 已被新 claim
  取代）立即 lost；连接/超时等 transient 错误在 lease 截止前重试，不能因
  一次 DB 抖动丢弃一个仍在合法 lease 内的长任务；到截止时间仍失败才取消
  child `Cancellation` 并标记 `lease_lost`。
- worker 同时 `select!` 等待 handler 与 `lease_lost` 通知；一旦 lease 丢失，
  立即 drop handler future 并返回 `LeaseLost`，不能等一个不响应取消的 handler
  永远挂住。
- handler 即使返回成功，若 `lease_lost`，worker 返回 `LeaseLost`，不调用
  `complete`。
- `complete/abandon/renew` 均为 token-fenced；`renew` 还要求
  `locked_until > NOW()`，0 行 → `JobError::LeaseLost`。过期的 worker 不得
  通过 heartbeat 复活一个已被视为可 reclaim 的 claim。

### 8.3 失败/重试/死信

- 失败：`attempt += 1`（由 worker/next_attempt 决定），backoff `available_at`。
- `deliveries > max_deliveries`：handler 执行前 `abandon(claim, false,
  "max deliveries exceeded")`。
- dead-letter 写入 `forge_jobs_dead` 与删除 queue 行同事务；失败时不得只写一边。
- `LeaseLost` 不计入 attempt；由新 claim 的 worker 继续。
- 重新入队同一 `id` 的 `ON CONFLICT (id)` 分支不得清空 `deliveries` 或覆盖
  活跃 claim；只有显式 dead-letter requeue 才重置 `deliveries=0`/`attempt=0`。

## 9. 运行历史与可观测（Plan B）

- 每次 claim 写 `forge_job_runs(status='running')`；完成/失败/死信/lease-lost
  更新终态与 `duration_ms/error`。
- Admin：
  - `GET /admin/jobs/runs?status=&name=&job_id=&limit=&offset=`
  - `GET /admin/jobs/runs/{id}`
  - 列表返回 `total`，不再依赖内存 recent。
- Metrics（bounded labels）：
  - `forge_jobs_enqueued_total{job}`
  - `forge_jobs_started_total{job}`
  - `forge_jobs_finished_total{job,outcome}`
  - `forge_jobs_duration_seconds{job}` histogram
  - `forge_jobs_backlog{state="pending|running|delayed|dead"}` gauge
  - `forge_jobs_oldest_pending_seconds` gauge
  - `forge_jobs_schedule_lag_seconds{schedule_id}` gauge（受 schedule 数量约束）
- `job` 标签只允许注册名；未注册一律 `unknown`，防止高基数。
- retention job（已有 `task.purge_dead_letters` 模式）清理 run 记录，默认 7 天。

## 10. 事务性入队（Plan C）

- 复用 `forge_events` outbox：业务事务写 `job.enqueue_requested`，事件携带
  `JobEnvelope`（name/payload/unique_key/priority/available_at/actor/trace/
  schedule_id）。
- relay 消费事件后调用 `enqueue_with`；`unique_key` 必填，保证重复投递幂等。
- 首批接入：payment settle / reconcile / refund；其余模块按需迁移。
- 在该 plan 落地前，关键路径仍必须在业务提交后检查 enqueue 错误并告警。

## 11. 安全

- 创建/更新 schedule 必须持有目标 job 权限（已修复，保持回归测试）。
- `create_schedule` 对已存在的 `id` 返回 409，不允许 upsert 覆盖；
  `update_schedule` 只更新已存在行。
- 调度执行使用 system worker 身份；schedule 行记录 `created_by_user_id`
  仅用于审计，不改变执行授权。权限撤销后不自动停用 schedule，这是显式策略；
  Admin 必须展示“运行身份为 system”。
- actor 快照 + `DirectoryJobActorValidator` 继续生效；system 任务无 actor，
  不触发 validator。
- dead-letter/run 记录不得包含 secret；payload 只在 queue 行保留，run 记录
  不复制 payload。

## 12. 迁移与回滚

1. 追加列/索引（Migration N+1、N+2），旧代码可忽略新列。
2. 回填：
   - `forge_jobs.status='running' WHERE locked_until IS NOT NULL`；
   - `forge_job_schedules.next_fire_at = next_after(now + 60)`（启动时应用计算，
     避免升级瞬间补发历史）；
   - `misfire_policy='catch_up_once'`。
3. 删除 `forge_job_schedule_fires`（Migration N+3）；dev 阶段允许，不提供
   数据迁移；升级前备份。
   Migration 25 之后旧 worker 的 `complete(id)` 不再具备 token，会被判
   `LeaseLost`；升级时应先停旧 worker 或接受这些 job 在 lease 到期后重投。
4. 代码与 schema 同一次合并；不允许旧 scheduler 与 new scheduler 双跑。
   滚动发布时必须先停 scheduler 再执行 26；旧 binary 不能连接已删除 fire
   ledger 的数据库。
5. 回滚：保留新增列；旧代码可运行（忽略列），但 fire ledger 删除不可逆，
   需要从备份恢复或接受计划重建。
6. **Breaking：** `unique_key` 从 pending-only 扩展为 active（pending/running）。
   依赖 `dedupe_running=false` 允许“运行中再入队”的调用方必须改用不同 key，
   或显式接受新的单活跃语义；升级文档与 CHANGELOG 必须写明。

## 13. 验收矩阵

| # | 场景 | 期望 |
|---|---|---|
| A1 | worker 在 claim 后、complete 前被杀 | 新 worker 在 lease 过期后 reclaim；`deliveries=2`；任务不丢 |
| A2 | 过期 worker 在 reclaim 后 complete | 返回 `LeaseLost`；新 claim 不被删除；不产生成功 run |
| A3 | 连续 crash 的 handler | `deliveries` 达到 `max_deliveries+1` 时死信；只写一条 dead letter |
| A4 | 两副本同时 dequeue | 只有一个 claim；另一个拿不到同一 job |
| A5 | 进程停机跨过多个 cron 周期 | 重启后只补发一次；`next_fire_at` 推进到未来 |
| A6 | 两副本同时 tick | 同一 `(schedule, fire_at)` 只 enqueue 一次 |
| A7 | scheduler enqueue 失败 | `next_fire_at` 不推进；`last_error` 可见；下一 tick 重试 |
| A8 | schedule 创建者无 job 权限 | 403；不得写入 schedule |
| A9 | `next_run` 查询 | 直接返回持久化值；月度/年度任务不为 null |
| A10 | 旧数据升级 | running 行状态正确；schedules 有未来 next_fire；无重复 fire |

## 14. 阶段映射与风险

| 阶段 | 内容 | Plan |
|---|---|---|
| A | durable scheduler + delivery/fencing | `plans/2026-12-10-jobs-execution-safety.md` |
| B | run history + metrics + Admin | 后续独立 plan |
| C | transactional enqueue | `plans/2026-12-10-jobs-transactional-enqueue.md` |

| 风险 | 影响 | 缓解 |
|---|---|---|
| claim token 改动面大 | 高 | 先改 trait + Memory/File，再改 Pg/worker；每步保持 suite 绿 |
| 旧数据 `status` 语义变化 | 中 | 迁移回填 running；unique 索引重建前先清理重复 pending |
| 调度升级瞬间补发 | 中 | 升级时将 `next_fire_at` 设为未来，misfire 默认只补一次 |
| 长事务/行锁竞争 | 中 | claim 批量上限 50；单行更新；索引覆盖 |
| run 表增长 | 中 | Plan B retention + 索引；不存 payload |
| 唯一键窗口仍可能重复 | 低 | 文档声明 at-least-once；Plan C outbox 消除 |
| 唯一键 active 语义是 breaking change | 中 | 在 UPGRADING/CHANGELOG 明示；依赖运行中重入的调用方改用不同 key |

## 15. 开放问题

None. 实现层面的选择已在 §6–§9 固定；Plan B/C 的数据模型在各自 plan 中细化。
