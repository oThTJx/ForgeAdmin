> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Release Readiness and Contract Fidelity

**Date:** 2026-12-04  
**Status:** Accepted (v2)  
**Supersedes:** v1 "Comprehensive Review Remediation"

## 0. Decisions taken after the comprehensive review

1. **交付形态：双轨。** 以“企业内部底座”为第一交付形态，但按对外开源标准验收：
   tag、单一 Unreleased CHANGELOG、升级指南、可复现镜像、干净 clone 可启动。
   我们不承诺社区 SLA；不因为“内部”而豁免发布纪律。
2. **主叙事改为：类型化 Admin 契约单源 + 编译期裁剪 + fail-closed + 单二进制。**
   Module / Bundle / Profile 降为实现细节，不再作为对外第一句话。
   对外必须能回答“为什么不直接用 ABP / Loco / Refine”。
   边界：这只改变对外文案；代码、目录与结构文档仍只用五词
   （Module / Bundle / Profile / Seam / Contribution）。
3. **MCP 只读投影进入 0.2，HTTP 传输与助手进入 0.3。** 0.1.x 不引入任何 LLM 运行时依赖。
   **0.2 MCP 裁决（2026-12-04 review）：** 只从 `AdminResourceSpec` 派生四个元工具
   （`admin.list_resources` / `admin.describe_resource` / `admin.query_records` /
   `admin.get_record`），**不依赖** Plan 1 `CapabilityCatalog`。任意 Query capability
   投影为工具属于 Plan 1 + Plan 4A 之后。助手不进 0.2。
   0.3 再开 HTTP MCP 与受控写入/助手。设计见
   `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`。

## 1. Why this round exists

全面审查（4 个独立域 + 人工抽验）的结论是：**工程内核 7.5 / 10，产品可交付性 3.5 / 10**。
不是缺功能，而是三类系统性风险：

| 风险 | 事实 | 后果 |
|------|------|------|
| 声明与实现不一致 | 文档说 catalog 单源、feature fail-closed、Profile 驱动；代码是手写 `match`、只校验 2/7 模块、api-minimal `let _ = router` | 使用者无法信任任何“已完成” |
| 发布路径断裂 | 运行时用 `CARGO_MANIFEST_DIR` 拼 profile；镜像只拷二进制；compose 不挂载 profile | `docker compose up --build` 无法启动 |
| 契约未驱动 UI | `admin-schema.json` 21 资源 / 145 字段的 `editor`、`labels` 全为空，`list/form/detail` 全为默认 `read_write`；`resources.ts` 735 行手写 | 契约变更不影响 UI；字段级权限无法落地 |

v1 计划中“Implementation complete and verified”的结论不成立，逐项校正见实施计划的状态表。

## 2. Scope of 0.1.x

- 打包与启动：profile/bundles 内嵌或外置；镜像可独立启动；任意 CWD 可运行。
- 组合真实性：link-time Module registry；catalog 无手写表；全量 feature fail-closed。
- 非 Admin Profile：`api-minimal` / `worker` 从 `resolved.modules` 组装并真实监听。
- 启动期 DI 校验：缺绑定在 `build()` 失败，不在第一个请求 500。
- 错误契约：SQLSTATE → 409/400/503；适配器只回 JSON envelope。
- 中文查询：percent-decode 按字节收集后 UTF-8 解码。
- Admin UI：资源表由 schema 派生；删除死适配层。
- 文档与门禁：tracked proto 消失；文档索引/命令/路径真实；ROADMAP 不再全“完成”；
  v0.1.0 tag；备份/恢复 runbook。
- 运维安全：登录锁定双桶、优雅关闭 join、安全审计硬失败。

## 3. Acceptance (executable)

1. 干净 clone 上 `cp .env.example .env` 并填入 `POSTGRES_PASSWORD` /
   `REDIS_PASSWORD` / `FORGE_ADMIN_PASSWORD` / `FORGE_METRICS_TOKEN` 后，
   `docker compose up -d --build` 使 API `/ready` 返回 200；镜像内不含源码树。
2. 把 `forge-admin` 二进制复制到任意目录运行，仍能解析 profile 并启动；`FORGE_PROFILE_DIR` 可覆盖。
3. `catalog` 中不存在手写 `match module_id`；profile 引用未编译模块时启动返回带模块 id 的错误。
4. 同一二进制以 `--profile api-minimal` 启动后 `GET /health` 返回 200；`--role worker` 不监听 HTTP，且模块集合来自 resolved profile。
5. 移除一个 Shared 绑定后 `host::build` 在监听前失败，错误信息含缺失类型名。
6. 唯一约束冲突返回 409；校验/外键失败返回 400/`validation_failed`；数据库不可用返回 503；
   axum 适配器不再输出 `text/plain`。
7. `?q=%E8%AE%A2%E5%8D%95` 解码为“订单”，并有针对 CJK 的过滤测试。
8. 在 Rust `AdminResourceSpec` 新增一个字段后，无需手改前端列定义即可出现在列表；
   对账测试能发现 schema 与 UI 的字段数不一致。
9. `git ls-files` 中不存在 `proto/forge/extension/**`、根 `packages/`、`templates/`、
   `examples/golden-path-ui/dist`；`docs/` 链接门禁有 fixture 级 RED/GREEN 证明，并接入 CI。
10. 存在 `docs/ops/BACKUP.md`，包含 pg_dump/PITR 与恢复演练步骤；迁移包含两阶段变更规范。
11. `ROADMAP.md` 不再把未验证项标记为“完成”；`CHANGELOG.md` 只有单一 `Unreleased`；
    存在 `v0.1.0` tag。
12. `scripts/security-audit.*` 在工具缺失或 advisory DB 不可达时**失败**，不再 soft-skip。

## 4. Non-goals

- 0.1.x 不做 MCP、助手、LLM 相关依赖（0.2 起）。
- 不复活 Extension / plugins / capabilities 世界观。
- 不引入第二套 HTTP 框架、第二套 ORM、第二个 Admin SPA。
- 不改变四维授权的语义与默认拒绝策略。
- 不做表单 DSL / codegen 主路径。
- 不在本轮重写前端框架（保留 Ant Design Pro + Refine hooks，仅删除死代码与重复层）。

## 5. Risks

| 风险 | 影响 | 缓解 |
|------|------|------|
| `inventory` link-time 注册在不同链接模式下漏项 | 模块静默缺失 | CI 断言“编译进来的模块 id 集合 == 预期集合” |
| 内嵌 profile 使改配置必须重编译 | 部署不灵活 | `FORGE_PROFILE_DIR` 覆盖优先；内嵌仅作默认 |
| schema 派生 UI 覆盖不了特殊字段 | UI 退化 | 保留 per-field override 逃生口，并测试 override 优先 |
| 启动期 DI 校验误伤可选服务 | 启动失败 | 只校验 `required` 绑定；可选服务显式标记 |

## 6. Open questions

- ~~MCP 服务端采用 `rmcp` 还是自实现 stdio JSON-RPC？~~ **已决：`rmcp`**（Plan 3B Task 7）。
- 对外开源时是否发布 `forge-kernel` / `forge-contracts` 到 crates.io？（影响 1.0 版本策略）
