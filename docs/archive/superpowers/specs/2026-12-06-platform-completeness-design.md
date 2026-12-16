> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: Forge Admin 功能完整性与可运营性（v0.2）

> **Superseded (WebAuthn Q4):** Login-assertion deferral is revoked by
> [`2026-12-07-enterprise-auth-tenancy-design.md`](./2026-12-07-enterprise-auth-tenancy-design.md).
> Treat Q4 Beta/no-assert acceptance as historical.
>
> **Superseded (tenancy):** § about `FORGE_TENANT_MODE=off|required` is obsolete;
> live mode is `single|multi` ([ADR-031](../../ADR/031-foundational-multi-tenancy.md)).

**Status:** Draft v2（2026-12-06，Q1–Q7 决策已写入第 9 节）
**Owner:** Platform
**Inputs:** 2026-12-06 全面审查（架构 / 安全 / 模块 / 前端 / 测试五条线）；`docs/STANDARDS.md`；ADR-021 / ADR-022。

## 1. Objective

把 Forge Admin 从“能启动、能演示”的平台骨架，推进到“每个启用的系统与模块都能被运营人员完整使用”的产品底座：

- **功能完整**：声明的每个能力都有后端、权限、审计、UI、持久化与失败路径。
- **逻辑清晰**：状态机、校验、幂等、作用域显式，不靠自由文本或人工 SQL 补流程。
- **流程闭环**：创建/配置 → 使用 → 观察 → 异常恢复 → 审计，可从 UI 完成。
- **可运营**：首启、日常运维、备份恢复、升级、故障处置有入口、有证据、有 runbook。
- **可维护**：单一事实来源、测试覆盖行为、无“生成物 + 手写映射”多重副本。
- **可控制**：默认拒绝、最小权限、租户/部门隔离、配额与限流、审批与撤销可执行。

本 spec 不引入新的顶层名词，不改变 Module / Bundle / Profile / Seam / Contribution 本体论，不重写产品前端，只把已声明的能力闭合。

## 2. Definition of Complete（能力闭环契约，CCC）

一个能力只有同时满足以下 8 条，才允许标记 **Complete**；否则标记 **Partial / Stub**，并在 UI 与文档中如实呈现。

1. **Contract**：类型化端点或 Admin 资源规格；显式状态机/枚举/校验；错误码与幂等语义。
2. **Persistence**：迁移、约束、索引、所有者/租户/部门列；保留与清理策略。
3. **Authorization**：权限码 + 资源动作 + 记录/字段/数据范围；拒绝路径有测试。
4. **Audit**：每次写操作记录 actor / action / target / before-after；可按资源与动作查询。
5. **UI**：菜单 → 页面 → API 可达；列表/创建/编辑/详情/动作齐全；有空/加载/错误/重试；i18n；按权限显隐。
6. **Recovery**：失败状态可见；重试/补偿/死信/恢复/撤销可操作；有 runbook。
7. **Observability**：health/ready/metrics 或审计/运行状态可观察；关键失败可定位。
8. **Evidence**：happy path、拒绝、校验失败、作用域、失败恢复均有自动化测试；文档与门禁一致。

**Proof 例外（仅限 case-analysis 等明确非产品 tracer）**：允许不满足 CCC，但必须（a）默认不进入产品 Bundle/Profile；（b）UI/文档明确标注 Proof；（c）不得以产品能力对外宣传。distribution/mall/affiliate 自本 spec 起不再是 Proof，必须满足 CCC。

## 3. Capabilities

### C1. 身份与访问闭环

- 用户生命周期：创建 → 分配角色 → 登录 → 禁用 → 会话撤销 → 审计可查。
- 角色编辑：权限树选择；服务端强制“授予集合 ⊆ 操作者权限集合”；禁止非超级管理员写入 `*`；禁止自提权。
- 角色删除必须重算持有者权限并撤销会话；角色-菜单授权必须实际影响导航。
- 部门树与 `dept` / `dept_scope`；`tenant` 等安全属性只能由受信路径写入。
- 部门范围必须进入用户/资源查询，不能只在策略层“可用”而列表不过滤。
- **多租户为可选模式**：默认 `FORGE_TENANT_MODE=off`；设为 `required` 时，资源必须声明 `tenant_id`，或在 `FORGE_TENANT_UNSCOPED_ALLOW` 中显式列出并记录启动警告；未声明且未列出 → 启动失败。CRM/mall/distribution 默认不带 tenant，需补 scoping 或显式接受“单租户”风险。
- 会话：列表、单条撤销、按用户撤销；`perm_version` 失效可观察。
- 企业认证：TOTP 为已注册即强制；**WebAuthn 在本期降级为 Beta**：只保留注册/撤销与安全状态展示，明确标注“登录断言未接入，不作为 MFA”，不得影响登录因子判断；API Key 有 TTL、权限子集、可撤销。
- 登录失败/锁定可按用户名与 IP 观察与处置。

### C2. 系统配置与治理

- 菜单：树形 CRUD、排序、`component_key`、双语标题、权限码；启用模块后菜单不得指向不存在的页面。
- 字典、参数：CRUD、类型/校验、缓存失效可观察；字典项字段必须与 API 契约一致（`type_code`）。
- 审计：按资源/动作/时间/actor 过滤；**服务端分页导出**，不是仅导出当前 500 行；保留策略可配置。
- 系统写操作（用户/角色/部门/菜单/字典/参数）必须进审计，不能只有通用 CRUD 审计。
- 监控：进程/运行状态、失败任务、最近登录、在线会话可下钻。

### C3. 任务与调度运营

- Job 目录、入队（幂等键）、运行列表/详情、失败原因、重试、死信重排/丢弃。
- 队列可观测：pending/running/retrying/failed 计数与列表；手动入队与调度触发都可追踪。
- 调度：CRON 校验、时区、下次运行时间、启用/暂停、删除；重复/非法表达式拒绝。
- 至少一个自动重试/保留/清理 Job；死信与重试流程有 runbook。
- 调度入队失败必须可见/可重驱；worker 必须能解析 actor 身份，不得把管理端任务直接死信。

### C4. 文件与对象存储

- 列表分页/筛选、上传（本地/S3）、下载鉴权、删除；大小/扩展名/配额限制。
- 上传意图：过期、重复完成、对象缺失、哈希/大小不符均有明确错误。
- 孤儿对象清理与配额告警可执行（脚本或 Job）。
- 上传/删除必须进审计；对象缺失时删除元数据仍可完成（不 wedged）。
- S3 直传（upload-url → complete）必须有页面入口，否则删除该端点，禁止“后端有、运营不可达”。

### C5. 消息与触达

- 收件箱：读/未读/全部已读/分配。
- 活动：草稿 → 受众预览 → 发送 → 每收件人投递状态 → 失败重试/取消；发送幂等（客户端键或服务端去重）。
- 渠道配置（InApp/Email/SMS/Log）与**可指定目标**的测试发送；投递失败可观察。
- 邮件/短信必须有收件人地址解析（user → email/phone）；无法投递的渠道不得在 UI 提供勾选。
- 至少一个真实驱动可用（SMTP 或 SMS）；其余渠道标注未启用，不得返回假成功。
- 退订/同意（consent）与抑制名单；至少一个渠道支持真实发送。
- 活动状态机与投递状态机显式；`sent` 不得掩盖失败投递；大受众必须分片/异步，不得在请求超时内串行循环。
- 活动作用域权限（`*.scope.dept/all`）实际参与受众解析，不得声明后不检查。

### C6. 集成与密钥保管

- Provider 目录、保存、测试、禁用、轮换；secret 只写不读，审计只记录字段名。
- 细粒度权限：读取可用伞形 `integrations.access`；**写入必须要求对应 kind 的 `integrations.<kind>.access`**，伞形权限不得替代写权限。
- 密钥缺失/解密失败/连接失败有 UI 状态与处置动作。
- 保存-应用原子性：持久化失败不得留下“已保存但未生效”的静默状态；boot apply 失败必须可见。
- 轮换：secret 可重写并可观测上次成功时间；pepper 变更不得静默毁掉全部密文。
- 支付 webhook：默认验签、时间窗重放保护、事件幂等；dry-run 仅允许 loopback 或显式配置。
- 支付 live 模式默认关闭；缺少平台公钥/API v3 key 时返回 503，不得静默接受。
- 微信支付 v3：必须解密 `resource` 密文并校验 `out_trade_no`，不得从密文直接读明文字段。
- 支付宝：验签之外必须校验 `trade_status` 与金额/订单号；已关闭/退款通知不得把订单置为已支付。
- 结算入队必须原子（claim + enqueue 同事务或可重驱）；事件有管理端可见性与重放入口。

### C7. C 端会员

- 短信/OAuth/微信登录：**默认非 dry-run**；OTP 不回显、不固定、有发送与验证限流。
- 会员：注册、登录、资料、绑定手机、登出、会话撤销。
- 管理端：列表 + 详情 + 状态变更（禁用/启用）+ 会话撤销；操作进审计。
- 来源 / 最后登录可观察；tenant 仅在启用时展示，未启用时标注“单租户”。
- 短信验证码必须有可持久化存储（重启/多副本可用）；真实短信驱动未实现时，登录入口必须标注不可用。
- 禁用会员在所有登录路径（短信/微信/OAuth）都被拒绝。

### C8. 参考业务模块（orders / crm）

**定位：参考实现（reference），不是可交付垂直。** 目标是演示平台能力与正确性，不补业务纵深。

- Orders：`draft → paid → cancelled` 最小状态机；`mark paid` / `cancel` 动作有权限、校验、审计；非法迁移拒绝；不实现订单行、金额拆分、库存、退款、支付渠道编排。
- Orders：数量/站点等字段校验；详情页可看到状态与审计；`tenant_id` 仅在 tenant 模式启用时由 principal 写入，否则保持可选。
- CRM：客户 → 联系人 → 商机 → 活动的关系字段可读、可在详情抽屉查看；修复 opportunity 的 `title` 字段与阶段枚举一致性；不实现自动时间线、阶段自动化、重复合并。
- CRM：导入逐行校验并报告失败行；导出→导入 round-trip 可用。
- 两者：软删/恢复/彻底删除、导入/导出、乐观锁、i18n、字段级权限、审计、作用域测试齐全；HTTP 级 happy/deny/validation 测试至少各一条。
- 两者默认按**单租户参考**运行：CRM 不声明 `tenant_id`；orders 保留 `tenant_id` 作为可选演示，但仅在 tenant 模式启用时写入。tenant 模式 required 时，未声明 tenant 的资源必须显式 allowlist，否则启动失败。

### C9. AI 平台

- Provider / Model / Purpose routing：保存、测试、启用/禁用；失败可诊断；**每次变更写审计**。
- Assistant：端点校验 `assistant.chat`；工具白名单显式（空 = 无工具，不是全部）；`sources` 配置生效；工具调用按当前用户权限二次校验；破坏性动作确认必须携带 `pending_tool` 并可从 UI 完成；会话隔离；工具调用审计持久化。
- KB：索引构建/重建、状态、按 audience 检索、引用返回；使用 `[assistant.knowledge].index` 配置，不硬编码路径。
- Durable runs：**有读路径与运营 UI**（列表/详情/步骤/审批/拒绝/产物/恢复），执行异步化，重启后可恢复；审批权限与启动权限分离；审批人不得自批；retention Job 真正被调度。
- MCP：只读工具白名单、会话鉴权、每次调用审计；管理端可查看工具与最近调用。
- Case-analysis：有入口与运行详情；否则不进入产品 profile。

### C10. 生态产品模块与 Profile

- **distribution / mall / affiliate 升级为产品模块**：必须有可运营闭环（菜单 → 页面 → 真实持久化 → 权限/审计 → 失败恢复），不得再以 Proof/placeholder 呈现；仍可默认关闭，但启用路径必须完整。
- distribution：补 `ResourceProvider` + 路由 + 真实页面（计划/返佣/计提），持久化 `distribution_accrual`；移除仅内存路径或明确标记 demo。
- mall：统一 CRUD 与 Capability 写入到同一持久化（`mall_order`），补 soft-delete/version、真实页面、失败恢复。
- affiliate：补运营入口（佣金/规则/结算记录至少一个页面与资源），或明确并入 distribution；不得只有 hook。
- 三个模块默认单租户；tenant 模式 required 时按 C1 规则 fail-closed 或显式 allowlist。
- health / worker：健康报告、worker 认领循环、优雅关闭可验证；`api-minimal` 证明非 Admin 绑定。
- 启用任一模块：schema → registry → 菜单 → 页面全链路可用，无死菜单。

### C11. 可运营性

- 首启：管理员引导、迁移、种子；**演示数据默认不进入生产**（需显式 `FORGE_SEED_SAMPLES=1` 或等价开关）。
- 日常：备份/恢复演练脚本、保留 Job、升级演练、配置校验、feature/profile 裁剪可验证。
- 故障：任务、消息、文件、集成、AI、租户各有一页 runbook（症状 → 诊断 → 处置 → 验证）。
- 观测：`/health`、`/ready`、`/metrics`（token）、关键计数（登录失败、投递失败、Job 失败、webhook 拒绝）；health 必须反映关键依赖，worker profile 有 probe。

### C12. 前端覆盖

- 每个启用的 menu `component_key` 都必须解析到页面；每个页面必须有空/加载/错误/重试状态。
- 每个声明的动作都有按钮或明确“只读”原因；按钮受权限控制。
- 非 CRUD 页面（files/jobs/sessions/campaigns/AI）同样按权限显隐动作，不能只靠后端 403 toast。
- 启用任何 feature-gated 模块（mall/distribution）必须同时生成 registry 页面；否则菜单不得出现。
- 没有页面的端点（security status、deliveries、upload-url、runs）要么补页面，要么删除；Final Checkpoint 前必须有 page→OpenAPI 覆盖断言（菜单可达页面对应已文档化路由，禁止“仅后端可运营”的静默面）。
- 运行时校验 schema checksum 与服务端 `/admin/meta`，漂移时提示而不是静默。
- i18n 中英键对齐；a11y 对比度与图标标签测试进 CI。
- 至少 1 条浏览器 e2e 覆盖：登录 → dashboard → CRUD → 上传 → Job 重试 → 活动发送 → 审计。

## 4. 当前状态与目标（2026-12-06）

| 系统/模块 | 当前 | 目标 | 主要缺口 |
|---|---|---|---|
| system | Partial+ | Complete | 字典项 UI/API 字段错位、系统写操作无审计、部门范围与角色菜单无效、删除角色不重算/撤销 |
| task | Partial | Complete | 无队列/运行历史可观测、调度 UTC-only/无下次运行/无 run-now、worker 对 actor 任务死信 |
| storage | Partial+ | Complete | 无配额/孤儿回收/审计、对象缺失时删除卡死、S3 直传无 UI |
| messaging | Partial | Complete | 无收件人地址解析、短信无真实驱动、活动无幂等/预览/重试、scope 权限未生效、测试不足 |
| integrations | Partial+ | Complete | 写权限被伞形权限替代、apply 非原子、无轮换、支付密文未解密、结算入队丢失、测试不足 |
| member | Partial | Complete | dry-run 已在途关闭；验证码仍仅内存、无真实短信、微信默认合成身份、无登出/撤销/资料编辑、管理端只有列表 |
| orders | Partial | Reference-Complete | 状态只读不可迁移、无动作、schema 未同步；不补订单行/库存/退款 |
| crm | Partial | Reference-Complete | opportunity 字段错位、枚举不一致、仅 1 个测试；不补自动时间线/合并 |
| assistant / KB / MCP | Partial | Complete | 确认链路 UI 断开、工具白名单为空=全部、无权限校验/审计、KB 索引路径硬编码 |
| durable runs / case-analysis | Partial | Complete | 只有 2 个 POST、无读路径/UI、同步执行、retention 未调度 |
| distribution / mall / affiliate | Partial (proof-grade) | Product | 需补 provider/路由/真实页面/统一持久化/权限审计 |
| health / worker | Partial | Complete | health 仅静态 ok、worker profile 把带 actor 的 Job 直接死信 |
| 前端 | Partial+ | Complete | 单测/a11y 未进 CI、运行时 checksum 未校验 |
| 发布证据 | Partial | Complete | fmt/frontend/clippy 收口中；MSRV **1.88**；全量 `ci.sh` / PG / e2e 证据待跑 |

## 5. Constraints

- 本体论不变：Module / Bundle / Profile / Seam / Contribution；禁止 Extension/plugins/capabilities 回潮。
- 单一产品前端 `apps/forge-admin/web`；禁止第二 SPA、迷你 ORM、内嵌 Temporal History、迷你 Langfuse。
- `AdminResourceSpec` Stable v1 只做加法；破坏需 `ADMIN_SPEC_VERSION` 升级 + ADR + CHANGELOG。
- 已发布迁移 1..N 冻结；新增行为走新版本；checksum 不可变。
- Profile 启用模块但未编译 feature → 启动失败；不得静默少挂。
- CI 必须在 Linux 与 Windows 主宿主机可跑；文档只允许声明 CI 真正执行的门禁。
- 默认安全：非 loopback 禁止 dry-run 捷径；租户模式 fail-closed；密钥/pepper 不得有可用默认值。
- 租户是可选模式：默认 off；required 时必须显式声明 scoped 或 allowlist unscoped；文档/UI 标注单租户模块。
- 每个能力变更必须带拒绝/校验/作用域/失败路径测试；仅 happy path 不算完成。
- 性能与兼容：单二进制、Postgres 15/16、Node 20/22、pnpm 11.22；**MSRV 1.88**（`home 0.5.12` 下限）；启用 `storage-s3` 的 all-features 构建要求 ~1.94.1，CI 用 stable 跑 all-features，并在文档标注 feature 级下限。

## 6. Non-goals

- 不新增业务垂直：订单行/库存/WMS/退款编排、CRM 自动化/重复合并、营销自动化引擎均不在本期。
- 不做多区域/多活、跨库分片、完整 SaaS 计费。
- 不重做 UI 视觉；仅补齐状态、动作、i18n、可达性。
- 不实现 WebAuthn 登录断言；本期降级 Beta 并移除 MFA 承诺。
- 不把 distribution/mall/affiliate 做成完整商业套件；本期只做可运营闭环，不做计价/结算/风控纵深。
- 不以代码生成器/低代码向导替代 Contribution + 测试。

## 7. Success

1. 能力矩阵：所有产品模块达到 Complete；orders/crm 达到 Reference-Complete；distribution/mall/affiliate 不再以 Proof 呈现。
2. `scripts/ci.sh` 在 Ubuntu 与 Windows 通过；fmt/clippy/schema/registry/strip/frontend/PG 全部真实执行。
3. `pnpm test`（含 a11y、schema、权限）进入 CI；至少 1 条浏览器 e2e 在 CI 通过。
4. 安全默认：非 loopback 下不存在 member/payment dry-run；租户模式 required 时，未声明 tenant 且未显式 allowlist 的资源在启动/查询均拒绝。
5. 运营闭环：演示数据默认关闭；备份/恢复与升级演练脚本可执行；审计可服务端分页导出。
6. 文档与门禁一致：`docs/TESTING`、`ROADMAP`、`AI-PLATFORM`、`BACKUP`、`INTEGRATIONS` 中每条“已验证”都能指向 CI 行或 runbook。
7. 无 P0/P1 安全缺陷；角色/用户提权、跨租户、webhook 伪造、AI 出网四类有回归测试。
8. 变更后 `cargo test -p forge-admin-server --tests`、`cargo test --workspace --all-features`、前端构建全绿。
9. 邮件/短信要么有可用的收件人解析与真实驱动，要么在 UI 明确禁用；一次支付通知只能结算匹配的订单一次（live 默认关闭，缺 key 返回 503）。
10. distribution/mall/affiliate 启用后菜单、页面、持久化、权限、审计全部可用；tenant 模式与单租户模块的冲突按 C1 规则 fail-closed。

## 8. Boundaries

- 触及：`crates/modules/*`、`crates/runtime/*`、`crates/adapters/*`、`apps/forge-admin/server`、`apps/forge-admin/web`、`bundles/`、`docs/*`、`scripts/*`、`.github/workflows`。
- 契约：`forge-contracts` 只做加法；`AdminResourceSpec` v1；Capability 元数据仍从属于 Contribution。
- 数据所有权：Profile 拥有迁移账本；模块通过 `MigrationContribution` 贡献片段；新表/列走新版本。
- 不改变：Module/Bundle/Profile 装配语义、单一 DI 图、前端 spec → admin → UI 分层。

## 9. Decisions（2026-12-06）

| # | 决策 | 影响 |
|---|---|---|
| Q1 | **多租户为可选模式**。默认 off；required 时资源需声明 `tenant_id` 或在 `FORGE_TENANT_UNSCOPED_ALLOW` 显式列出并启动警告；未声明且未列出 → 启动失败。CRM/mall/distribution 不补 tenant 列，文档/UI 标注“单租户”。 | C1/C8/C10；Phase 0 Task 3 改为 scope 声明/allowlist；Phase 3 不再为每个模块加 tenant 列 |
| Q2 | **orders/crm 保持参考实现**。只修正确性、关系、状态最小闭环与测试；不补订单行、库存、退款、CRM 自动化/重复合并。 | C8；Phase 3 任务 23–26 缩小范围 |
| Q3 | **distribution/mall/affiliate 升级为产品**。必须补 provider/路由/真实页面/统一持久化/权限审计；默认仍可关闭，但启用路径完整。 | C10；Phase 3 增加三个模块的闭环任务 |
| Q4 | **WebAuthn 降级 Beta**：保留注册/撤销与状态展示，移除“作为 MFA”的承诺；登录仅 TOTP/recovery。理由：登录断言需要完整 ceremony/挑战/浏览器 e2e，当前收益低于成本；继续展示为 MFA 会误导。 | C1；Phase 1 Task 10 改为降级/文案/测试 |
| Q5 | **演示数据加显式开关**：`FORGE_SEED_SAMPLES=1` 才写入 orders/crm 样例；管理员/菜单种子保持默认。 | C11；Phase 0 Task 8 |
| Q6 | **MSRV 升至 1.88**（与 `Cargo.toml`/CI/`home 0.5.12` 一致）；`storage-s3`/all-features 依赖 `aws-sdk-s3` 约要求 1.94.1，CI 用 stable 跑 all-features，文档标注 feature 级下限。 | §5 兼容约束；Phase 0 Task 6 |
| Q7 | **实现支付 live**：微信 v3 `resource` 解密 + `out_trade_no`/金额校验，支付宝 `trade_status` + 金额校验；live 默认关闭，缺 key 返回 503；claim + enqueue 原子化，事件管理端可见/可重驱。理由：integrations 作为产品模块，保留“接受但丢单”的半实现比关闭更危险。 | C6；Phase 2 Task 19 扩展 |
