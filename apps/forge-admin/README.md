---
audience: developer
status: active
title: Forge Admin
---

# Forge Admin

- 开箱中后台产品：**Admin Profile**（`profile.toml` + `server` + `web`），模块来自 `crates/modules/`（清单 [`modules.toml`](../../modules.toml)）。
- 默认 feature：`crm` / `member` / `module-ai` / `module-payment` / `module-distribution` / `module-mall` / `module-cms` + `profile-health` / `profile-worker`（权威清单 `apps/forge-admin/server/Cargo.toml`）。`profile.toml` 里的 `[ai]` / `[assistant]` / `[agent.runs]` 只是策略；要启用路由还需编译对应 Cargo feature，并对 Module 做 Profile 启用。
- 助手示例：`--features module-assistant -- --profile apps/forge-admin/profile.assistant.toml`（默认 Profile **不**启用该 Module，也不携带 `[assistant.*]` 策略）。
- commerce bundle（distribution/mall/CMS）由默认 Admin profile 加载；`case-analysis` 是可选 Proof（需 host feature）。
- 前端是单一 Ant Design Pro SPA，内部分层为 `app → layout → ui → runtime → core → spec`，页面在 `src/modules`。详见 [docs/FRONTENDS.md](../../docs/FRONTENDS.md) 与 [ADR-021](../../docs/ADR/021-module-bundle-profile.md)。

产品文档入口：

- [快速开始](../../docs/GETTING-STARTED.md)
- [配置参考](../../docs/CONFIGURATION.md)
- [用户指南](../../docs/USER-GUIDE.md)
- [AI 平台指南](../../docs/AI-PLATFORM.md)
- [故障排查](../../docs/TROUBLESHOOTING.md)
- [测试与证据](../../docs/TESTING.md)

## 5 分钟启动

```bash
# Postgres(55432) + API(3020) + web(:5180)
PG_BIN=/d/software/PostgreSQL/bin bash scripts/dev-admin-stack.sh
```

或手动：

```bash
# 0) 首次：起 Postgres（:5432）
docker compose up -d

# 终端 1 — API（默认 :3020；必须提供 Postgres 连接串）
FORGE_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5432/forge \
  cargo run -p forge-admin-server

# 终端 2 — 前端（仓库根目录）
pnpm install
pnpm dev              # Ant Design Pro :5180
```

浏览器打开 **http://127.0.0.1:5180**  
默认账号：用户名 `admin`，密码来自必填环境变量 `FORGE_ADMIN_PASSWORD`（≥8 位且含字母+数字；`admin123` 等弱口令会被拒绝），入口 `admin`。Web 通过 `/api` 代理到 API。

> **持久化**：产品 host 使用 Postgres（`FORGE_DATABASE_URL` 必填）：用户、会话、角色、菜单、部门、字典、参数、登录日志、用户扩展、审计、任务队列均落库；迁移是版本化的：`0001_baseline.sql` 冻结，后续 `NNNN_*.sql` 前向追加（ADR-033），启动只应用未应用的版本并做 checksum 校验；并幂等种子 admin。宿主启动 `JobWorker` 消费 `PgJobQueue`，并按 UTC cron 触发定时任务；定时任务持久化在 `forge_job_schedules`，可在任务页增删改（示范 `demo.echo` 每分钟），并查看已注册任务与死信。

> **部署安全默认**：`FORGE_ADMIN_PASSWORD` 必填且过策略校验；CORS 默认关闭；非回环绑定必须设置 `FORGE_METRICS_TOKEN`；`/docs` 默认仅在回环开启（`FORGE_EXPOSE_DOCS`）；登录限流默认按连接对端地址计桶，放在反向代理后请设置 `FORGE_TRUST_FORWARDED=1`；登录表单默认要求图形验证码；同一账号连续 5 次登录失败锁定 15 分钟；Redis/Pg 会话均哈希存储，列表只返回 opaque kick id。

> **可观测**：默认输出 `tracing` 到 stderr。以 `cargo run -p forge-admin-server --features otel` 构建并设置 `FORGE_OTLP_ENDPOINT=http://127.0.0.1:4317` 即导出 OTLP（gRPC）；接入 Langfuse/Tempo/Jaeger 等外部系统。OTLP 导出由 `forge-obs` 提供；需要跨服务追踪时使用 `forge_contracts::obs::TraceContext::from_headers` / `forge_obs::inject_traceparent` 在自有中间件或出站客户端中显式接续，宿主不会隐式改写请求链路。

> **文件存储**：本地磁盘是默认后端，根目录由 `FORGE_STORAGE_LOCAL_ROOT`（默认 `./data/files`）固定；S3 / OSS 兼容后端在 Admin → 文件配置中切换。文件元数据落在 `forge_files`，并记录 provider/fingerprint。上传使用 owner-bound、会过期的 intent，完成后调用 `POST /admin/files/{intent_id}/complete`；字节走 API 代理或直传对象存储（`UploadDelivery::Direct`），完成时校验 owner、大小与内容类型。列表/下载按上传者 + `storage.access.all` 范围过滤。

> **Excel 导入/导出**：`mount_resource_crud` 自动为每个资源挂载 `GET {prefix}/export.xlsx`（按当前筛选与数据范围导出，10,000 行上限）与 `POST {prefix}/import`（body `{"content_base64":"..."}`，首行表头须为资源字段名，逐行走 `create` 权限与审计，单批 5,000 行）。订单页已提供「导出 Excel / 导入 Excel」按钮与失败行提示。

> **数据范围**：资源声明 `.scope_by_dept("dept_id")` 时，行级范围由身份属性 `data_scope`（`all` / `dept_and_sub` / `dept` / `custom` / `self`）与 `dept_scope` 决定，而不是独立权限码；系统在用户保存与部门树变更时写入 `dept_scope`（本部门 + 全部后代 id），多实例即时生效；资源未声明该列时自动忽略。订单资源已带 `dept_id` 作为示范。

> **软删除 / 回收站**：资源声明 `.soft_delete("deleted")` 后，删除变为置位（列表/详情/编辑均不可见，客户端无法直接写该列），并自动挂载 `GET {prefix}/recycle`、`POST {prefix}/recycle/{id}/restore`、`DELETE {prefix}/recycle/{id}`（均要求资源的 `delete` 动作权限并沿用行级范围）；恢复/彻底删除均写审计。订单页提供回收站弹窗。

> **批量操作**：所有资源自动挂载 `POST {prefix}/batch-delete`（body `{"ids":[...]}`，单次 ≤500，逐行鉴权/软删除/审计，返回 `{deleted, failed:[{id,error}]}`，单行失败不影响其余）。订单列表勾选后可批量删除。
