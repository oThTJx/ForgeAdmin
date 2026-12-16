---
audience: developer
status: active
title: Forge domain structure（复杂 Module 内部组织）
---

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

## 4. 当前边界（按上下文）

模块清单以 `modules.toml` 为准；以下只记录已经稳定的上下文划分，不维护行数快照。

| Module | 上下文（端口） |
|--------|----------------|
| mall | merchant / catalog / ordering / aftersale / cart / marketing / membership / review / settlement |
| system | roles / menus / depts / tenants / dicts / config / profiles / login logs / dashboard |
| ai | lifecycle / connections / deployments / policies / prompts / usage |
| messaging | publisher / campaign / inbox / deliveries / suppressions / templates / unsubscribe |
| distribution | rules / distributors / network / accrual / ledger / withdrawals |
| payment | bindings / attempts / notifications / refunds / reporting |
| member | lookup / writes / admin / sessions |
| storage | stored files / upload intents |
| task | schedules（单一角色，不拆） |

迁移片段仍按模块（owner）登记；行数、文件数不是判据（§2.4）。

## 5. 验证

```bash
cargo check -p <crate>
cargo check -p <crate> --features postgres
cargo test -p <crate>
# PG contract test：FORGE_TEST_DATABASE_URL=... cargo test -p <crate>
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

触及前端资源或权限时追加 `node scripts/check-admin-frontends.mjs`。

## 6. 评审清单

1. 这个改动属于哪个上下文？该上下文是否拥有对应不变量、端口、迁移与权限？
2. 规则是否只写在领域层？适配器里是否出现业务判断（状态门控、金额/库存计算）？
3. 同一端口是否有多个实现？是否有参数化 contract test 跑全部实现？
4. 端口方法集是否服务单一角色？新增方法是否让不相干的调用方被迫依赖？
5. 是否为了"减行数"而拆？拆完变更边界是否真的更小？
