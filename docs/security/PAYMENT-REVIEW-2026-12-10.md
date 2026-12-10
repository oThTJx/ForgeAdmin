# 支付模块全面审查（2026-12-10）

> 审查对象：`forge.module.payment`（`crates/modules/forge-module-payment`、
> `forge-module-payment-api`、`crates/adapters/forge-payment-wechat`、
> `forge-payment-alipay`），以及其在 Admin/Orders/Web 中的接入面。
>
> 对照基准：Stripe PaymentIntents / Webhooks、Adyen Notifications、
> Shopify Payments、微信支付 API v3、支付宝开放平台。
>
> 结论：整体架构方向正确（服务端金额权威、适配器隔离、binding 级回调、
> Outbox 结算、CAS 状态机），但交付前存在 2 个会让支付**完全不可用**的
> 协议级缺陷、3 个可能造成**重复扣款/资金悬空**的控制缺陷，以及一批
> 可运维性缺口。P0/P1 已在本次审查中修复并补测试；剩余项见 §7。

---

## 0. 结论摘要

| 级别 | 数量 | 状态 |
| --- | --- | --- |
| P0（阻断上线） | 2 | 已修复 |
| P1（资金/租户安全） | 6 | 已修复 |
| P2（一致性与可运维性） | 8 | 7 已修复，1 待决策 |
| P3（工程与体验） | 6 | 记录，未实施 |

已实施改动均保持既有架构约束：金额权威仍在 payable resolver；支付模块不
直接写业务表；HTTP 仍由 Axum 路由树承担；结算仍走 Outbox + Job + Sink；
未引入第二套支付权威。

---

## 1. 审查范围与方法

### 1.1 代码范围

- 契约：`crates/modules/forge-module-payment-api/src/{types,adapter,error,service}.rs`
- 领域：`crates/modules/forge-module-payment/src/{model,config,schema,service,webhooks,reconcile,recovery,jobs,capabilities,admin_routes,routes_member}.rs`
- 存储：`src/store/{mod,memory,postgres}.rs`
- 适配器：`crates/adapters/forge-payment-{wechat,alipay}/src/lib.rs`
- 宿主装配：`apps/forge-admin/server/src/{host.rs,listeners/mod.rs,wiring/jobs.rs}`
- 业务接入：`crates/modules/forge-module-orders/src/payment_bridge.rs`
- 前端：`apps/forge-admin/web/src/admin/modules/payment/*`
- 数据与规范：`docs/ADR/027-payment-architecture.md`、支付设计/实施计划、
  `bundles/payments.bundle.toml`、`modules.toml`

### 1.2 方法

1. 逐文件静态审查（状态机、并发、幂等、签名、金额、租户、错误映射）。
2. STRIDE-lite 威胁建模（§2.3）。
3. 以主流支付平台的失败模式做检查表（重复扣款、回调重放、金额篡改、
   退款悬挂、密钥轮换、对账缺口、限流）。
4. 对发现项做最小必要重构，并以测试锁定行为；执行标准/依赖边检查。

### 1.3 说明

本次审查期间工作区存在**并发的、与支付无关的改动**（task/jobs/worker、
scheduler、vite 配置、部分 docs）。这些改动不由本次审查产生；本文只对
支付相关文件负责。最终提交前应把并发改动与支付改动分开审阅。

---

## 2. 架构与主流对齐

### 2.1 现状链路

```text
C 端 /member/payments
  -> PaymentService.create_payment
     -> PayableResolver（业务模块，唯一金额/币种权威）
     -> 幂等键 (tenant, source, payable, key) -> attempt
     -> PaymentRuntime 快照（binding/method/adapter 不可变）
     -> adapter.create_order（微信/支付宝协议细节封在 adapter）
  -> 返回 PaymentAction（二维码/跳转/App 参数）

Provider 回调 POST /webhooks/payment/{provider}/{binding_public_id}
  -> 按 binding 选择 verifier（原始字节验签）
  -> 校验 merchant/app/seller/tenant/amount/currency/state
  -> CAS pending/unknown -> paid
  -> notification 唯一键去重 + Outbox(payment.settled)
  -> Job -> SettlementSink（业务模块，幂等）

退款 POST /member/payments/{attempt_id}/refunds
  -> 预留额度（attempt 已付金额 - 未失败退款）
  -> adapter.create_refund
  -> 本地 pending/unknown/succeeded/failed
  -> 恢复任务按 pending/unknown 轮询 query_refund
```

### 2.2 与主流产品对照

| 能力 | Stripe / Adyen / Shopify | 本实现 | 评价 |
| --- | --- | --- | --- |
| 金额权威 | 服务端 Price/Order 计算 | PayableResolver | 一致 |
| 幂等 | Idempotency-Key，作用域账户+端点，重放返回原响应 | 作用域 `(tenant, source, payable, key)`，重放返回原 attempt | 一致，作用域更细 |
| 回调验签 | HMAC/RSA + 时间窗 + event id 去重 | 原始字节 RSA/HMAC 验签 + 5 分钟时间窗（微信 SDK）+ `(binding,event_id)` 唯一 | 一致 |
| 回调绑定 | 账户/终端级 endpoint | binding public id + 应用/商户/租户/金额/币种校验 | 更严格 |
| 状态机 | 明确终态与 CAS | pending/unknown/paid/failed/closed/expired/refund* + CAS | 一致 |
| 结算投递 | 事务 Outbox + 重试 + 幂等消费 | Outbox + job + sink 幂等 | 一致 |
| 退款异步 | Refund 对象 + refund webhook | 无退款回调验签；轮询 | **缺口** |
| 支付过期 | PaymentIntent 超时/自动关闭 | 有 `expires_at` 列但从未写入 | **缺口** |
| 限流/风控 | 端点级限流 + Radar/风控 | 无 | **缺口** |
| 对账 | 结算报表/账单 | 无（ADR 明确非目标） | 可接受 |
| 多租户 | 每账户隔离 | 代码支持 tenant，但 member 端固定 `default` | 债 |

### 2.3 信任边界与 STRIDE-lite

| 边界 | 不可信输入 | 资产 | 主要威胁 | 现有控制 |
| --- | --- | --- | --- | --- |
| C 端 HTTP | payable/method/idempotency/return_url/client_type | 下单权、资金 | 越权支付、金额篡改、参数注入 | Bearer payer auth、服务端 payable、return_url 精确白名单、幂等键 |
| Provider 回调 | headers/body/query | 结算权 | 伪造、重放、错配商户/应用、金额篡改 | 原始字节验签、时间窗、binding 匹配、金额/商户/应用校验、event 去重 |
| 管理端配置 | application/merchant/binding/method/secrets | 商户密钥、路由 | 越权改配置、跨租户接管、密钥泄露 | 权限点、audit、写-only secret、租户谓词 |
| Vault/密钥 | 私钥、平台公钥、APIv3 key | 签名能力 | 泄露、过期密钥继续可用 | Debug 脱敏、密钥版本、有效期窗口（本次修复） |
| Job/Outbox | payload | 结算副作用 | 重复投递、伪造事件 | 事务 Outbox、unique_key、sink 幂等、redrive 仅限已应用通知 |
| 多租户 | tenant_id | 数据隔离 | 跨租户读写 | 查询均带 tenant；本次修复 upsert 接管 |

---

## 3. 关键发现

> 标注「已修复」的项已包含代码与测试；「待决策/未实施」见 §7。

### P0 — 阻断上线

#### P0-1 微信 `out_trade_no` 超出 32 字符，微信支付全部失败（已修复）

- 证据：`UuidPaymentIdGenerator::next_id` 生成 `trade_` + UUID simple（32 hex）
  = **38 字符**；微信支付 v3 要求 `out_trade_no` 为 6–32 位
  `[0-9A-Za-z_-|*]`，超长会被网关直接拒绝。
- 影响：微信 Native/JSAPI/小程序/App/H5 全场景创建订单失败，属于发布阻断。
- 修复：
  - `crates/modules/forge-module-payment/src/service.rs`：`trade` 前缀裁剪为
    26 hex，总长固定 32；其他 ID 不受影响。
  - `crates/adapters/forge-payment-wechat/src/lib.rs`：创建/退款前校验
    `out_trade_no` 6–32、`out_refund_no` 6–64 及字符集，超限直接
    `PAYMENT_INVALID_REQUEST`，不再把协议错误带到网关。
  - 测试：`generated_trade_number_fits_wechat_contract`、
    `non_cny_currency_and_oversized_trade_numbers_are_rejected`。

#### P0-2 支付宝 APP 支付返回了网关 URL，客户端 SDK 无法调起（已修复）

- 证据：`AlipayAdapter::create_order` 的 `AppOrder` 分支使用
  `append_query(&self.gateway_url, &form)`，得到
  `https://openapi.alipay.com/gateway.do?...`；支付宝 APP SDK 需要的是
  **签名后的 order string**（`app_id=...&biz_content=...&sign=...`），不含
  gateway 前缀。
- 影响：AlipayApp 场景 100% 无法调起。
- 修复：APP 分支改为 `serde_urlencoded::to_string(&form)`；测试
  `app_payment_returns_order_string` 增加“不得以 http 开头”的断言。

### P1 — 资金与租户安全

#### P1-1 同一 payable 可创建多个活跃 attempt，重复扣款无告警（已修复）

- 证据：`payment_attempts` 仅对 `(tenant,source,payable,idempotency_key)` 唯一；
  不同幂等键可为同一订单创建多个 attempt。第二次支付成功后，
  `OrdersSettlementSink` 对已 `paid` 订单返回 `AlreadyApplied`，Job 记录
  `already_applied` 后正常结束，**没有任何异常/退款动作**。
- 影响：用户重复扫码/重复下单可被扣两次款；对账前不可见。
- 修复（三层）：
  1. 服务层：`create_payment` 先查 `find_attempt_by_payable`；活跃态直接复用，
     已支付/退款态返回 `PAYMENT_CONFLICT`。
  2. 存储层：新增迁移 fragment 6，部分唯一索引
     `payment_attempts_active_payable_idx (tenant,source,payable) WHERE status IN ('created','submitting','pending','unknown')`，
     并发创建由数据库兜底；冲突时回查活跃 attempt 返回 `Existing`。
  3. 测试：`a_second_idempotency_key_reuses_the_live_attempt_for_the_same_payable`、
     `a_paid_payable_cannot_be_charged_again`。
- 注意：这是行为变更。活跃 attempt 会阻止新 attempt；放弃支付应调用
  `close`。上线前需清理历史重复活跃行（见 §5）。

#### P1-2 已支付 attempt 的重复/后置回调会再发一次结算事件（已修复）

- 证据：`PaymentWebhookService::handle` 在 `attempt.status == Paid` 时
  `transition=None` 但仍构造并写入 `payment.settled` Outbox；`EventEnvelope`
  的 ID 是随机生成，因此新 event id 会再入队一次结算 Job。
- 影响：正常结算不会重复入账（sink 幂等），但会产生重复 Job、放大下游压力，
  并让“重复回调不重复结算”的契约失效。
- 修复：`Paid` 分支只记录 `Duplicate` notification，立即返回 Ok，不再产生
  结算事件；`Rejected`（签名有效但非成功态）也落库，便于运营排查。
- 测试：`a_late_notification_for_a_paid_attempt_is_a_duplicate_without_another_settlement`。

#### P1-3 已支付订单的查询/退款被“实时金额一致”卡死（已修复）

- 证据：`query_payment`、`refund` 在读取 attempt 后重新 resolve payable，并
  要求 `amount/currency` 与 attempt 完全一致；订单改价、加赠品、关闭后，
  用户无法查询支付结果，也无法退款。
- 影响：支付成功后业务侧改单是常态，这是可用性与售后阻断。
- 修复：读/退款只保留 resolver 的**所有权校验**（防止读他人订单），金额与
  币种以 attempt 快照为权威；结算侧仍校验金额（sink 内）。
- 测试：`query_remains_readable_after_the_payable_amount_changes`、
  `refund_uses_the_attempt_snapshot_after_the_payable_amount_changes`。

#### P1-4 微信 `PAYERROR` 被当成 pending，且验签结果无条件 `succeeded=true`（已修复）

- 证据：微信 query 映射 `"NOTPAY" | "USERPAYING" | "PAYERROR" => Pending`；
  verifier 直接 `succeeded: true`，不看 `trade_state`。
- 影响：`PAYERROR` 是终态失败，却被永久视为 pending，reconcile 无法收敛；
  非成功通知若被 SDK 接受，也会被当作成功结算。
- 修复：
  - `PAYERROR -> Failed`；`REFUND -> Paid`（已收款后发生退款）；
  - `succeeded = trade_state == "SUCCESS"`，抽成 `notification_succeeded` 并加单测；
  - 支付宝非成功 `trade_status` 不再在 adapter 内抛错，而是返回
    `succeeded=false`，由 webhook 记录 `Rejected` 并拒绝结算。
- 测试：`pay_error_query_maps_to_failed`、`only_success_trade_state_settles`、
  `closed_trade_is_not_success`。

#### P1-5 信任公钥的有效期窗口被忽略（已修复）

- 证据：`HostWechatPaymentFactory` / `HostAlipayPaymentFactory` 只判断
  `key.enabled`、provider、scope，未使用 `valid_from_unix/valid_until_unix`。
- 影响：轮换后过期密钥仍可验签，旧签名重放/密钥退役后的攻击面扩大。
- 修复：`ProviderTrustKey::is_active_at(now)`（`integrations-api`），宿主工厂
  按当前时间过滤；测试 `trust_key_respects_rotation_validity_window`。
- 运维要求：新密钥的 `valid_from` 必须 <= 当前时间，旧密钥设置合理的
  `valid_until`，否则会导致“无可用密钥”而验签失败（fail closed）。

#### P1-6 管理端 upsert 可跨租户接管 binding/method（已修复）

- 证据：Postgres `upsert_binding`/`upsert_method` 使用
  `ON CONFLICT (id) DO UPDATE` 且未带租户谓词；admin 按
  `(tenant,id)` 查不到他租户行时，会直接覆盖其 `tenant_id`。
- 影响：租户 A 的管理员可用已知 id 把他租户的 binding 改到自己租户名下，
  路由与密钥绑定被劫持。
- 修复：
  - SQL 增加 `WHERE table.tenant_id = EXCLUDED.tenant_id`，0 行受影响返回
    `PAYMENT_TENANT_CONFLICT`；
  - 内存存储同样拒绝跨租户 id；`public_id` 冲突单独报错；
  - 路由把冲突映射为 409，`validate_*_identity` 增加 tenant 比较。
- 测试：`binding_ids_cannot_be_taken_over_by_another_tenant`。

#### P1-7 允许“启用方法 + 禁用 binding”的配置组合（已修复）

- 证据：`put_method` 与 loader 只校验 tenant/provider/scene，未校验
  `method.enabled && !binding.enabled`；运行期 `method_runtime` 才拒绝。
- 影响：配置保存成功但支付不可用，且快照发布成功，问题延迟到用户侧暴露。
- 修复：`validate_method` 与 `PaymentRuntimeLoader::load` 均 fail closed；
  测试 `enabled_method_requires_an_enabled_binding`。

### P2 — 一致性与可运维性

| 编号 | 问题 | 状态 | 说明 |
| --- | --- | --- | --- |
| P2-1 | pending 退款永不重新查询 | 已修复 | 恢复任务原来只扫 `submitting/unknown`；现在包含 `pending`，按 5 分钟节流重新入队 `payment.refund` |
| P2-2 | `close` 在并发回调后返回 500 | 已修复 | 关闭前/关闭后都回查本地状态；已终态直接返回，CAS 冲突回查后返回终态或 409 |
| P2-3 | payer 鉴权把 403/5xx 都映射成 401 | 已修复 | Forbidden→403，配置不可用→503，Internal→500 |
| P2-4 | 回调忽略 query 参数 | 已修复 | `payment_callback` 现在把 query 解析进 `RawNotification.query` |
| P2-5 | 内存 store 的 `out_trade_no` 唯一性检查是死代码 | 已修复 | 原来用 `(tenant,out_trade_no)` 查按 `(tenant,id)` 键控的 map；改为值扫描 |
| P2-6 | 适配器接受非 CNY 币种 | 已修复 | 微信/支付宝均仅支持 CNY；提前拒绝，避免“本地 USD、网关 CNY”的金额/币种错配 |
| P2-7 | `allowed_return_urls` 只做校验、未真正传给网关 | 已修复 | 支付宝 Page/Wap 增加顶层 `return_url`；微信 H5 在 `h5_url` 追加 `redirect_url` |
| P2-8 | 退款缺少异步通知与终态兜底 | **待决策** | 微信退款 `notify_url=None`，依赖 5 分钟轮询；建议实现退款通知验签或明确的轮询 SLA |
| P2-9 | 明确的“订单不存在”被当作瞬时错误 | **待决策** | `ORDER_NOT_EXIST`/`ACQ.TRADE_NOT_EXIST` 会让 unknown attempt 无限重试；需定义宽限期与终态 |
| P2-10 | 无支付过期/自动关闭 | **待决策** | `expires_at` 列未写入；叠加 P1-1 的复用策略，僵尸 pending 会阻塞新支付，必须补关闭/过期任务 |

### P3 — 工程与体验

1. **限流与风控缺失**：C 端创建/退款、webhook 验签（RSA）均无端点级限流；
   建议网关限流 + 每 payer/每 payable 的创建配额 + 验签失败计数告警。
2. **多租户债**：`HostPaymentPayerAuth` 固定 `tenant_id="default"`，member
   模块无 tenant 概念；当前产品单租户可用，但 ADR 宣称的多租户未真正打通。
3. **管理端退款缺失**：Admin 只能看退款列表，不能发起退款或按 id 查询；
   客服/财务流程只能走 C 端接口。
4. **观测性**：已有 `payment.*` 域事件，但缺“支付成功率、unknown 时长、
   重复回调、退款悬挂、密钥轮换失败”仪表盘与告警阈值。
5. **对账**：ADR 明确不做总账；至少应提供日终“支付/退款流水 vs 渠道账单”
   的导出与差异报告。
6. **测试缺口**：live provider 测试默认 ignored；Postgres store 的并发
   （双回调、双创建）与迁移升级未在 CI 覆盖；建议加 Testcontainers 集成。

---

## 4. 已实施的重构与修复

### 4.1 支付域

- `service.rs`
  - 交易号长度约束（微信 32 位上限）。
  - 幂等键长度上限（128）。
  - 同一 payable 只允许一个活跃 attempt；已支付禁止再次创建。
  - 查询/退款不再依赖实时 payable 金额。
  - `close` 幂等化（终态返回、CAS 冲突回查）。
- `store/{mod,postgres,memory}.rs`
  - 新增 `find_attempt_by_payable`。
  - 创建冲突时先按幂等键回查，再按活跃 payable 回查。
  - upsert 的租户不可变约束。
  - 恢复扫描包含 pending 退款。
- `schema.rs`
  - 新增 fragment 6：活跃 attempt 部分唯一索引。
- `webhooks.rs`
  - 已支付 attempt：记录 Duplicate，不产生结算事件。
  - 非成功通知：记录 Rejected 后拒绝。
- `config.rs`
  - 启用方法必须挂在启用 binding 下（保存与发布双重校验）。
- `routes_member.rs`
  - payer 鉴权错误分级；回调 query 透传。

### 4.2 适配器

- `forge-payment-wechat`
  - `out_trade_no/out_refund_no` 长度与字符集校验。
  - 仅 CNY。
  - `PAYERROR -> Failed`；`REFUND -> Paid`。
  - `succeeded` 由 `trade_state` 决定。
  - H5 `redirect_url`。
- `forge-payment-alipay`
  - APP 返回 order string（无 gateway 前缀）。
  - 仅 CNY。
  - Page/Wap 顶层 `return_url`。
  - 非成功 `trade_status` 返回 `succeeded=false`，由 webhook 统一拒绝并落库。

### 4.3 宿主与契约

- `integrations-api`：`ProviderTrustKey::is_active_at`。
- `host.rs`：微信/支付宝工厂按有效期过滤信任公钥。
- `admin_routes.rs`：租户冲突 409；身份比较包含 tenant。

### 4.4 测试

新增/更新 20+ 用例，覆盖：交易号长度、APP order string、非 CNY、
超长单号、`PAYERROR`、非成功通知、重复回调不重复结算、活跃 attempt 复用、
已支付禁止再支付、改价后查询/退款、close 幂等、租户接管、密钥有效期、
启用方法/禁用 binding、pending 退款恢复、内存 store 唯一性。

---

## 5. 兼容性与上线注意

1. **迁移 fragment 6**：部分唯一索引在存在历史重复活跃 attempt 时会创建
   失败并阻止启动（fail closed）。上线前执行：
   ```sql
   SELECT tenant_id, source, payable_id, count(*)
   FROM payment_attempts
   WHERE status IN ('created','submitting','pending','unknown')
   GROUP BY 1,2,3 HAVING count(*) > 1;
   ```
   对重复行先关闭/对账，再发布。
2. **创建语义变更**：同一 payable 的第二次 `create_payment`（不同幂等键）
   会返回原活跃 attempt，而不是新建。客户端应按 `attempt_id` 轮询；放弃时
   调用 `close`。已支付订单再次创建返回 409。
3. **支付宝 APP**：返回值从 URL 变为 order string，客户端/SDK 调用方式需
   同步确认（这正是官方 SDK 期望的形态，但属于 wire 行为变更）。
4. **信任公钥有效期**：新密钥 `valid_from` 必须已生效；旧密钥设置
   `valid_until` 后请确认新密钥已部署，否则回调验签会 fail closed。
5. **退款恢复**：pending 退款现在每 ≥5 分钟轮询一次；如渠道限流，调整
   `payment.recover` 的 `older_than_secs` 与批量上限。
6. **禁用 binding 的顺序**：`put_binding` 现在会拒绝“binding 已禁用但其
   method 仍启用”的组合；请先禁用 methods，再禁用 binding，否则返回 409
   （运行时快照也会 fail closed）。

---

## 6. 验证记录

执行环境：Windows / Rust workspace（2026-12-10）。

```text
cargo test -p forge-module-integrations-api \
           -p forge-payment-alipay -p forge-payment-wechat \
           -p forge-module-payment -p forge-module-orders --tests
=> 全部通过（含新增用例；live provider 用例按设计 ignored）

cargo check -p forge-admin-server
=> Finished（默认 features 含 payment/wechat/alipay）

cargo clippy -p forge-module-payment -p forge-module-payment-api \
             -p forge-module-integrations-api \
             -p forge-payment-alipay -p forge-payment-wechat \
             -p forge-module-orders --all-targets
=> 无本次改动引入的 warning（仅依赖 forge-storage 既有 warning）

powershell -File scripts/check-standards.ps1   => standards OK
powershell -File scripts/check-dep-edges.ps1   => dependency edges OK
```

未验证项（需环境）：Postgres 集成测试（并发创建/双回调/迁移升级）、
真实微信/支付宝沙箱、前端页面 e2e。

---

## 7. 后续路线图（建议优先级）

1. **支付过期与自动关闭（P0 运营风险）**
   - 创建时写 `expires_at`，并按渠道设置 `time_expire`（微信）/
     `timeout_express`（支付宝）。
   - 恢复任务对“超过 N 分钟未支付”的 attempt 调用 `close_order`，确认关闭后
     置 `expired`；关闭失败或查询为已支付则进入人工队列。
   - 解决活跃 attempt 复用导致的僵尸阻塞。
2. **退款异步化与终态收敛**
   - 微信退款通知（`REFUND.SUCCESS/ABNORMAL/CLOSED`）验签 + 本地幂等；
   - 或明确轮询 SLA（当前 5 分钟）并在 Admin 展示 `pending` 时长告警。
3. **明确“订单不存在”的终态**
   - 创建请求超时后，先 query，再按宽限期判定 `ORDER_NOT_EXIST`；
   - 超过宽限期置 `failed` 并告警，避免 unknown 无限重试。
4. **限流与风控**
   - 创建/退款按 payer + IP + payable 限流；webhook 验签失败计数与封禁；
   - 对同一 payer 的短时间多笔支付做二次确认/告警。
5. **管理端退款与详情**
   - 增加按 attempt/refund 查询、发起退款、重驱动结算的权限化操作；
   - 展示 `failure_code`、`trade_state`、`config_version`、`key_version`。
6. **对账与观测**
   - 日终导出支付/退款流水，和渠道账单比对差异；
   - 仪表盘：成功率、unknown 时长、重复回调率、退款悬挂、验签失败。
7. **多租户**
   - member 会话携带 tenant，`HostPaymentPayerAuth` 不再固定 `default`；
   - 为跨租户读路径增加负向测试。
8. **测试**
   - Testcontainers 跑 Postgres store 并发用例；
   - 沙箱 live 测试纳入发布前门禁（或 nightly）。

---

## 附录 A：本次改动文件

```text
crates/modules/forge-module-integrations-api/src/types.rs
crates/modules/forge-module-integrations-api/tests/contract.rs
crates/modules/forge-module-payment/src/{service,config,schema,webhooks,admin_routes,routes_member}.rs
crates/modules/forge-module-payment/src/store/{mod,memory,postgres}.rs
crates/modules/forge-module-payment/tests/{service,webhooks,config,store,recovery,schema}.rs
crates/adapters/forge-payment-wechat/{Cargo.toml,src/lib.rs,tests/contract.rs}
crates/adapters/forge-payment-alipay/{src/lib.rs,tests/contract.rs}
apps/forge-admin/server/src/host.rs
```

## 附录 B：关键失败场景核对表

| 场景 | 修复前 | 修复后 |
| --- | --- | --- |
| 微信下单 | 单号 38 位，网关拒绝 | 32 位，本地前置校验 |
| 支付宝 APP 调起 | 返回 gateway URL | 返回 order string |
| 同一订单重复支付 | 可创建多个 attempt，第二笔静默 AlreadyApplied | 活跃复用 / 已支付 409 + 部分唯一索引 |
| 重复/后置回调 | 再发一次结算事件 | Duplicate 落库，不发事件 |
| 改价后查询/退款 | 金额不一致报错 | 以 attempt 快照为准 |
| 微信 PAYERROR | 永久 pending | Failed |
| 过期平台公钥 | 仍可验签 | 有效期过滤 |
| 跨租户 upsert | 可覆盖他租户行 | 租户谓词 + 409 |
| 启用方法/禁用 binding | 保存成功、运行期才报错 | 保存与发布 fail closed |
| 退款 pending | 不再轮询 | 每 ≥5 分钟恢复 |
| 并发 close/回调 | 500 | 回查终态/409 |
