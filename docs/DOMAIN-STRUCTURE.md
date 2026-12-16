# Forge domain structure（复杂 Module 内部组织）

适用范围：`crates/modules/<kind>/forge-module-*` 中承载真实业务、且内部存在多个子域的 Module。
本文件是 §2.7 的展开；不变量以 [`STANDARDS.md`](STANDARDS.md) §2.7 为准，本文件负责判据、盘点与迁移顺序。
典型对照实现：[`forge-module-payment`](../crates/modules/platform/forge-module-payment) + [`ADR-027`](ADR/027-payment-architecture.md)。

## 1. 不变量

| # | 不变量 | 违反后果 |
|---|--------|----------|
| I1 | **变更边界即模块边界**：一个子域 = 一组只随彼此变化的文件；领域类型、规则、存储端口、适配器、路由、权限、迁移片段同属一个子域 | 一处业务改动横跨多个巨型文件，评审与合并失控 |
| I2 | **领域规则无 I/O**：不变量（状态机、库存、金额、额度、次数）写在纯领域层，由单元测试固定；存储适配器只做持久化 | 同一规则在多个适配器中各写一遍，行为静默分叉 |
| I3 | **端口即角色**：trait 代表一个消费者角色；两个调用方使用方法集几乎不相交时必须拆 trait | God trait 迫使所有调用方依赖全部方法，改动半径放大 |
| I4 | **一个事实一个来源**：同一业务规则只能有一处权威实现；同一端口存在多个后端时必须共享 contract test，否则不得保留第二个产品实现 | 两个"事实来源"长期漂移，测试只覆盖一个 |
| I5 | **传输层不承载规则**：handler 只做协议映射与授权，application service 只做跨上下文编排，规则在领域层 | 规则散落在路由与 SQL 中，无法单测 |
| I6 | **跨上下文只经应用服务或显式事件**：上下文之间不得直接读写彼此的表或内部存储 | 隐式耦合成网，任何子域都无法独立演进 |
| I7 | **先固定行为再重构**：结构性改动前先有用例固定现状（characterization），改动后行为不变 | 重构与行为变更混在一起，无法判断回归来源 |
| I8 | **规范只写不变量与判据**：数值、字段清单、像素、宽度等易变事实由代码单一来源承担，文档只引用 | 文档与代码互为第二事实来源 |

## 2. 判据

### 2.1 何时拆成独立上下文（满足 ≥ 2 条）

- 有自己的不变量或状态机（订单生命周期、库存预留、佣金冻结）。
- 有自己的权限码或管理入口（`mall.order.manage`、`mall.settlement.manage`）。
- 有自己的表与迁移片段，生命周期独立（退款单 vs 商品）。
- 有自己的变更节奏或负责人。

权限码与前端入口是既有信号：如果一个域已经有独立权限码和独立页面，后端把它压进共享门面即为错位。

### 2.2 何时拆 trait

- 两个消费者使用的方法集合交集 < 30%，或互不相交 → 拆。
- 单个端口超过 20 个方法 → 必须能指出"它是单一角色"，否则拆。
- 为测试方便而合并的"万能 store"不算单角色。

### 2.3 何时允许两个后端实现

必须同时满足：

1. 有共享 contract test，参数化跑全部后端；
2. 适配器内无业务规则（规则在领域层，见 I2）；
3. 内存实现明确是 test double，不承载产品行为差异。

不满足任一条 → 删除其一，或先补测试再谈保留。

### 2.4 非判据

- 行数不是拆分依据；生成代码、映射表、迁移文本可以很长。
- 文件数量不是质量指标。
- "以后可能扩展"不是提前拆分的理由；按当前变更边界拆。

## 3. 标准形态

```text
<module>/src/
  mod.rs                 # 共享类型 + 端口 trait（过渡期保留聚合门面 CommerceStore）
  ports/<context>.rs     # 上下文端口（方法多时独立成文件）
  <backend>/mod.rs       # 适配器状态与共享辅助
  <backend>/<context>.rs # 每个上下文的适配器实现（pg / memory）
  <context>/domain.rs    # 纯规则：状态机、校验、金额/库存计算（无 I/O）
  routes/<context>.rs    # 传输映射 + 授权，调用 application service
```

物理目录可按上下文或按适配器组织（context-first / backend-first），判据是变更边界而不是目录形状；同一上下文的端口、两个适配器与路由必须能被一处定位。
商城当前形态：端口在 `commerce/mod.rs`，适配器为 `commerce/pg/<context>.rs` 与 `commerce/memory/<context>.rs`，路由为 `routes/<context>.rs`，handler 已收窄到具体端口；`commerce/ordering/domain.rs` 承载定价、优惠、运费、佣金、积分与订单状态规则，`commerce/aftersale/domain.rs` 承载退款上限、支付状态、佣金回冲与退货流转；库存增减保留为适配器内的符号约定（两端已等价）。

依赖方向固定：

```text
routes -> application service -> context ports -> adapters -> tables
                 \-> domain (纯)
```

约束：

- 跨上下文协作只发生在 application service（如 `place_order` 需要库存与优惠），不写回对方适配器。
- 每个上下文一个 MigrationContribution 片段；禁止跨上下文共享表写入。
- 每个上下文沿用既有权限码；不为拆文件而改 URL、权限码、resource id。
- 对外 HTTP 路径保持稳定；拆分只改文件与端口，不改契约。

## 4. 全项目盘点（2026-12-14）

| Module | src 行数 | 主要症结 | 分类 | 波次 |
|--------|---------:|----------|------|------|
| mall | 17,314 | `CommerceStore` 79 方法；`pg.rs` 5,676 / `memory.rs` 5,610（85 同名函数，含约 1,550 行仅跑内存的测试）；`routes.rs` 3,889/97 handler | 错位：权限码与前端已分 10 域，后端压成 1 个 | W1 |
| system | 16,133 | `CatalogStore` 42 方法；`catalog.rs` 1,149 + `pg_catalog.rs` 1,389；`routes/system.rs` 2,670、`users.rs` 2,136 | 部分分层，身份/RBAC/租户混在一个 catalog | W2 |
| messaging | 10,177 | `publisher.rs` 2,177；`campaign.rs` 1,779（`CampaignStore` 21）；`routes.rs` 1,504 | 投递与营销活动未分上下文 | W3 |
| payment | 8,523 | `PaymentStore` 33 方法；`store/postgres.rs` 1,369；`admin_routes.rs` 1,313 | 已分层 + ADR-027，测试充分；仅端口偏宽 | W4 |
| ai | 7,226 | `store.rs` 2,692/66 函数；`admin_plane.rs` 1,891；`routes.rs` 1,397 | 供应方/路由/用量/提示词未分 | W3 |
| storage | 5,569 | `FileStore` 17；`store.rs` 687 + `pg_store.rs` 747 | 端口偏宽；双实现有测试 | W4 |
| integrations | 3,757 | `routes.rs` 1,107 | 传输层偏重 | W4 |
| distribution | 3,500 | `network.rs` 955 + `network_pg.rs` 1,185（22 同名函数）；`MemberDistributionService` 18 | 双实现 + 端口边界模糊 | W4 |
| member | 3,328 | `auth.rs` 986；`MemberStore` 20；`store.rs` 679 + `pg_store.rs` 801 | 端口偏宽；双实现有测试 | W4 |
| task | 2,429 | `routes.rs` 1,047；`schedules.rs` 376 + `pg_schedules.rs` 568 | 双实现 | W4 |
| cms | 1,305 | 结构尚可；无测试 | 补测试 | W4 |
| assistant / orders / crm / affiliate / 小模块 | < 2,700 | 无结构性问题 | 保持 | — |

判读口径：`memory.rs` 含内联测试，行数不等于适配器复杂度；但"测试只跑内存实现"本身违反 I4。

进度（2026-12-14）：

- **mall**：`CommerceStore` 已拆为 9 个上下文端口（merchant / catalog / ordering / aftersale / cart / marketing / membership / review / settlement）；`pg/` 与 `memory/` 各 9 个适配器文件；`routes/` 按 9 个上下文拆文件，143 处 `store()` 调用已收窄到具体端口；`ordering/domain.rs` 抽出定价、优惠分摊、运费、佣金、积分与订单状态规则，`aftersale/domain.rs` 抽出退款上限（含税）、支付状态、佣金回冲与退货流转（共 14 个领域单测）；跨后端 contract test 已落地（`tests/contract.rs`）。迁移片段拆分涉及已冻结的版本 1 校验和，单列为后续任务。

- **system**：`CatalogStore` 已拆为 9 个端口（roles / menus / depts / tenants / dicts / config / profiles / login logs / dashboard）；`catalog/` 与 `pg_catalog/` 各 9 个子文件；`routes/system/` 按 roles/menus/depts/dicts/params 拆分，`routes/users/` 按 crud/guards/password 拆分；既有 16 个测试文件全部通过。W2 完成。

- **ai**：`store.rs` 已拆为 `store/`（lifecycle / connections / deployments / policies / prompts / usage + 3 个 sink）；`admin_plane.rs` 已拆为 `admin_plane/`（8 个上下文）；`routes/` 按 overview / connections / credentials / models / routes / limits / prompts / usage 拆分。W3 完成。

- **messaging**：`publisher.rs` 已拆为 `publisher/`（4 个上下文 + MessagePublisher）；`campaign.rs` 已拆为 `campaign/`（4 个端口 × Memory/PG + snapshot）；`routes/` 按 inbox / campaigns / deliveries / suppressions / templates / unsubscribe 拆分。W3 完成。

- **distribution**：`MemberDistributionService` 已拆为 6 个端口（rules / distributors / network / accrual / ledger / withdrawals），`network/` 与 `network_pg/` 各 6 个子文件；已补跨后端 contract test（`tests/member_network_contract.rs`，memory 常开、PG 由 `FORGE_TEST_DATABASE_URL` 启用）。

- **payment**：`PaymentStore` 已拆为 5 个端口（bindings / attempts / notifications / refunds / reporting），`store/memory/` 与 `store/postgres/` 各 5 个子文件；既有 11 个测试文件全部通过。

- **member**：`MemberStore` 已拆为 4 个端口（lookup / writes / admin / sessions），`store/` 与 `pg_store/` 各 4 个子文件；既有 8 个测试文件全部通过。

- **storage**：`FileStore` 已拆为 2 个端口（stored files / upload intents），`store/` 与 `pg_store/` 各 2 个子文件；12 个测试文件全部通过。

- **task**：`ScheduleStore` 是单一角色（8 方法），不拆端口；已补跨后端 contract test（`tests/contract.rs`，memory 常开、PG 由 `FORGE_TEST_DATABASE_URL` 启用）。
- **cms**：补模块贡献与内容校验测试；修复内存实现 `get_published` 未优先返回租户内容（PG 已按租户优先）导致的漂移。

## 5. 目标结构

### 5.1 mall（按既有权限码/前端 Tab 划 9 个上下文）

| 上下文 | 端口职责 | 现有入口 |
|--------|----------|----------|
| merchant | 商家、模式约束 | `mall.merchant.manage` / MerchantsTab |
| catalog | 类目、品牌、运费模板、商品、SKU、库存调整 | `mall.product.manage`、`mall.inventory.adjust` / ProductsTab、CatalogTab |
| ordering | 下单、支付、发货、收货、取消、超时、物流事件 | `mall.order.manage` / OrdersTab |
| aftersale | 退款、退货 | `mall.refund.manage` / RefundsTab、AfterSalesTab |
| cart | 购物车 | 会员侧，无管理权限 |
| marketing | 团购、砍价、积分活动、秒杀、满减、优惠券 | `mall.promotion.manage` / MarketingActivitiesCard、PromotionsTab、FlashSalesCard、ClubTab |
| membership | 会员等级、账户、流水、签到 | `mall.member.manage` |
| review | 评价与审核 | `mall.review.manage` |
| settlement | 商家账本、余额、结算、报表、发票 | `mall.settlement.manage`、`mall.invoice.manage` / ReportsTab |

订单状态机与库存不变量进 `ordering/domain.rs`、`catalog/domain.rs`，两个适配器不得各自实现。

### 5.2 system

`identity`（users）、`rbac`（roles/menus/permissions）、`tenancy`、`config`、`security`（mfa/api_keys/webauthn）、`monitor`。
`CatalogStore` 42 方法按聚合拆为 `UserStore` / `RoleStore` / `MenuStore` / `PermissionStore` / `TenantStore` / `ConfigStore`；`catalog.rs` 与 `pg_catalog.rs` 同步按聚合拆分，复用既有 16 个测试文件做 contract test。

### 5.3 ai

`provider`（凭据、连接、模型目录）、`routing`（RouteKey、策略、预算）、`usage`（调用、成本）、`prompt`、`platform`（admin plane）。
边界遵循 [`ADR-026`](ADR/026-ai-model-gateway.md)：业务只经 `AiGateway`，上下文不直连上游。

### 5.4 messaging

`campaign`（活动与 `CampaignStore`）、`delivery`（publisher/channels/render/templates）、`inbox`、`consent`（preferences/suppress/unsubscribe）、`audience`。
投递重试与活动编排分开；consent 检查由投递端口统一执行，不得在活动侧重复实现。

### 5.5 distribution / member / storage / task / payment

- distribution：`network`（推荐树）、`commission`、`withdrawal`、`settlement`；`network.rs` 与 `network_pg.rs` 收敛为一个端口 + contract test。
- payment：`PaymentStore` 33 方法按 `intents` / `refunds` / `bindings` / `rate_limit` 拆端口；分层与 ADR 保持不变。
- member：`auth` / `profile` / `tags`；`MemberStore` 按聚合拆。
- storage：`FileStore` 按 `objects` / `policies` / `intents` 拆。
- task：`schedules` 端口 + 双实现 contract test。

## 6. 迁移波次与验证

- **W0（本轮）**：本规范 + §2.7 接入 + 边界图。不改业务代码。
- **W1 mall**：✅ 跨后端 contract test（characterization）→ ✅ 按 9 个上下文拆端口与适配器 → ✅ 拆 `routes/` 并把 143 处 `store()` 收窄到具体端口 → ✅ `ordering/domain.rs` 与 `aftersale/domain.rs` 抽出金额、状态与退款规则。迁移片段拆分因涉及冻结的版本 1 校验和，单列为后续任务；URL、权限码、resource id 保持不变。
- **W2 system**：✅ `CatalogStore` 42 方法按 9 个聚合拆端口，`MemoryCatalog` / `PgCatalog` 按上下文拆文件（默认方法与文档注释保留）→ ✅ `routes/system/`（roles/menus/depts/dicts/params）与 `routes/users/`（crud/guards/password）按子资源拆分。URL、权限码、resource id 保持不变。
- **W3 ai + messaging**：✅ ai `store.rs` / `admin_plane.rs` / `routes.rs`；✅ messaging `publisher.rs` / `campaign.rs` / `routes.rs`。W3 完成；URL、权限码、resource id 保持不变。
- **W4 收口**：✅ distribution（含 `member_network_contract`）、payment、member、storage 已按端口拆 Memory/PG；✅ task 跨后端 contract test；✅ cms 最小测试并修复租户覆盖漂移。W4 完成（PG 用例需显式设置 `FORGE_TEST_DATABASE_URL` 运行）。
- **W5 规范瘦身**：✅ `STANDARDS.md` 头部新增"只写不变量与判据"维护规则；前端 §4.8–4.10 改为"表面选择 + 控件语义"原则，像素/宽度移回 `DIALOG_WIDTHS` / `dialogs.css`；LOC 预算归 ADR-024；移除日期戳规则。W5 完成。

每个波次的验证：

```bash
cargo check -p <crate>
cargo check -p <crate> --features postgres
cargo test -p <crate>
# PG：FORGE_TEST_DATABASE_URL=... cargo test -p <crate>
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

触及前端资源或权限时追加 `node scripts/check-admin-frontends.mjs`。

## 7. 评审清单

1. 这个改动属于哪个上下文？该上下文是否拥有对应不变量、端口、迁移与权限？
2. 规则是否只写在领域层？适配器里是否出现业务判断（状态门控、金额/库存计算）？
3. 同一端口是否有多个实现？是否有参数化 contract test 跑全部实现？
4. 端口方法集是否服务单一角色？新增方法是否让不相干的调用方被迫依赖？
5. 是否为了"减行数"而拆？拆完变更边界是否真的更小？
