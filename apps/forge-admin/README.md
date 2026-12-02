# Forge Admin

开箱中后台产品：**Kernel crates + 编译期插件 + 五套可替换前端壳**（Ant Design Pro / shadcn-admin / vue-vben-admin / soybean-admin / TailAdmin）。  
每套壳自带 `src/admin-core`（Vue 另 `src/admin-vue`），自包含、可单独复制构建，不依赖其他 app；各自只做布局与 `componentKey → 页面` 映射。详见 [docs/FRONTENDS.md](../../docs/FRONTENDS.md)。

## 5 分钟启动

```bash
# Postgres(55432) + API(3020) + 五套前端(5180-5184)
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
pnpm dev:shadcn       # :5181
pnpm dev:vben         # :5182
pnpm dev:soybean      # :5183
pnpm dev:tailadmin    # :5184
```

浏览器打开 **http://127.0.0.1:5180**  
默认账号：用户名 `admin`，密码来自必填环境变量 `FORGE_ADMIN_PASSWORD`（≥8 位且含字母+数字；`admin123` 等弱口令会被拒绝），入口 `admin`。Web 通过 `/api` 代理到 API。

> **持久化**：产品 host 使用 Postgres（`FORGE_DATABASE_URL` 必填）：用户、会话、角色、菜单、部门、字典、参数、登录日志、用户扩展、审计、任务队列均落库；启动时执行版本化迁移（`forge_migrations`）并幂等种子 admin。宿主启动 `JobWorker` 消费 `PgJobQueue`，并按 UTC cron 触发定时任务；定时任务持久化在 `forge_job_schedules`，可在任务页增删改（示范 `demo.echo` 每分钟），并查看已注册任务与死信。

> **部署安全默认**：`FORGE_ADMIN_PASSWORD` 必填且过策略校验；CORS 默认关闭；非回环绑定必须设置 `FORGE_METRICS_TOKEN`；`/docs` 默认仅在回环开启（`FORGE_EXPOSE_DOCS`）；登录限流默认按连接对端地址计桶，放在反向代理后请设置 `FORGE_TRUST_FORWARDED=1`；登录表单默认要求图形验证码；同一账号连续 5 次登录失败锁定 15 分钟；Redis/Pg 会话均哈希存储，列表只返回 opaque kick id。

> **可观测**：默认输出 `tracing` 到 stderr。以 `cargo run -p forge-admin-server --features otel` 构建并设置 `FORGE_OTLP_ENDPOINT=http://127.0.0.1:4317` 即导出 OTLP（gRPC）；接入 Langfuse/Tempo/Jaeger 等外部系统。该构建同时启用 W3C 跨 HTTP 追踪：入站 `traceparent` 会作为 `http.request` span 的父上下文（响应回显 `x-trace-id` 便于排查），出站可调用 `forge_obs::inject_traceparent(&mut headers)` 继续链路；未带或非法 `traceparent` 时自建根 span。

> **文件存储**：字节落 `FORGE_STORAGE_DIR`（默认 `./data/files`），元数据落 `forge_files`。上传受 `FORGE_MAX_UPLOAD_BYTES`（默认 10 MiB）与 `FORGE_UPLOAD_EXTS`（逗号分隔扩展名白名单）限制；列表/下载按上传者 + `storage.access.all` 范围过滤。

> **Excel 导入/导出**：`mount_resource_crud` 自动为每个资源挂载 `GET {prefix}/export.xlsx`（按当前筛选与数据范围导出，10,000 行上限）与 `POST {prefix}/import`（body `{"content_base64":"..."}`，首行表头须为资源字段名，逐行走 `create` 权限与审计，单批 5,000 行）。订单页已提供「导出 Excel / 导入 Excel」按钮与失败行提示。

> **部门数据范围**：策略启用 `PermissionPolicy::default().scope_by_dept("dept_id")` 后，拥有 `{resource}.scope.dept` 权限的主体只能看到/写入 `dept_id` 落在自己部门子树内的行（`{resource}.scope.all` 优先）。系统在用户保存与部门树变更时把 `dept_scope`（本部门 + 全部后代 id）写入用户 attrs，多实例即时生效；资源未声明该列时自动忽略。订单资源已带 `dept_id` 作为示范。

> **软删除 / 回收站**：资源声明 `.soft_delete("deleted")` 后，删除变为置位（列表/详情/编辑均不可见，客户端无法直接写该列），并自动挂载 `GET {prefix}/recycle`、`POST {prefix}/recycle/{id}/restore`、`DELETE {prefix}/recycle/{id}`（均要求资源的 `delete` 动作权限并沿用行级范围）；恢复/彻底删除均写审计。订单页提供回收站弹窗。

> **批量操作**：所有资源自动挂载 `POST {prefix}/batch-delete`（body `{"ids":[...]}`，单次 ≤500，逐行鉴权/软删除/审计，返回 `{deleted, failed:[{id,error}]}`，单行失败不影响其余）。订单列表勾选后可批量删除。

> **通知中心**：新建用户自动收到欢迎通知，管理员重置密码会通知目标用户；`GET /admin/notifications`（分页、`?unread=1`、返回 unread 计数）、`POST /admin/notifications/read`、`POST /admin/notifications/read-all`，数据仅限本人；顶栏铃铛展示未读数并每分钟刷新。

> **服务器监控**：`GET /admin/system/monitor`（需 `system.monitor.access`）返回主机名/系统/内核/架构/运行时长、整机 CPU 与核心、内存、进程 RSS/CPU/线程、磁盘列表；基于 `sysinfo`，页面每 10 秒刷新并显示数据库就绪状态。菜单「监控 → 服务器监控」。

> **可选 Redis**：设置 `FORGE_REDIS_URL` 后，**会话、验证码挑战、登录锁定**改由 Redis 承担（JSON 会话 + TTL、`GETDEL` 单次验证码、`INCR`+锁键），Postgres 仍是用户/业务数据的事实来源；不设置则全部走 Postgres。`docker compose` 默认带 Redis（`redis:7-alpine`）。启用的是编译期 feature（`forge-auth/redis`、`forge-admin-system/redis`），host 已默认开启。

> **Prometheus 指标**：`GET /metrics` 输出 0.0.4 文本格式——`forge_http_requests_total{method,route,status}`、`forge_http_request_duration_seconds` 直方图（含 `+Inf`）、`forge_http_requests_in_flight`、`forge_process_uptime_seconds`；路由标签用路由模板（如 `/admin/users/{id}`），404/405 记为 `(unmatched)`，基数受控。设置 `FORGE_METRICS_TOKEN` 后需带 `?token=`。

> **幂等键**：登录后的写请求（POST/PUT/PATCH/DELETE）可带 `Idempotency-Key`（8–128 可见字符，建议 UUID）。首个响应按 方法+路径+key 存取 24 小时，重试原样回放并附 `Idempotency-Replayed: true`；并发同 key 返回 409；5xx 自动释放以便重试。存储落 `forge_idempotency_keys`（多实例共享），无 key 的请求零开销。

> **乐观锁**：资源声明 `.optimistic_lock("version")` 后，新建行 `version=1`；PUT/PATCH 必须携带当前版本（body 的 `version` 或 `If-Match: "N"`），不一致或缺失返回 409，成功后服务端自增。SQL 层用 `UPDATE ... WHERE id=$ AND version=$` 原子校验（内存 Provider 同样在锁内比较），避免读改写竞态；订单资源已启用，编辑表单自动携带隐藏版本字段。

接口类型：API 运行后执行 `pnpm --filter forge-admin-web types:api`（读取 `http://127.0.0.1:3020/openapi.json`）生成 `src/api-types.ts`。

Docker：`docker compose up -d --build` 一键起 Postgres + Redis + API + Web（nginx，`/api` 反代到 API）。

列表视图：用户/角色/菜单/部门/字典/参数/订单等列表页支持「列设置」（显示/隐藏列）与命名「视图」（保存/应用/删除列组合）；状态按 `用户 + 资源` 存 localStorage，切换用户互不影响，至少保留一列。

健康检查：
- 存活：`GET /health`（进程存活即 200）。
- 就绪：`GET /ready`（对数据库 `SELECT 1`；不可用返回 503）。
- 接口文档：`GET /docs`（Swagger UI，加载 `/openapi.json`）。
- 退出：收到 Ctrl-C / SIGTERM 后停止接收请求、取消后台 worker 与调度、执行模块 shutdown（10s 上限）。

```powershell
powershell -File scripts/smoke-forge-admin.ps1
```

## 仓库怎么拼

| 路径 | 角色 |
|------|------|
| `apps/forge-admin/server` | Host：DI、中间件、`.module(...)` + `ExtensionHost` 组装 |
| `apps/forge-admin/web` | 壳：登录布局；`componentKey → 页面` |
| `crates/extensions/forge-extension-api` | 扩展契约：`Extension` / manifest / preflight |
| `crates/extensions/forge-extension-host` | 可选扩展宿主：preflight → modules |
| `crates/capabilities/forge-admin-system` | 第一方核心：用户/角色/菜单/部门/字典/参数/会话/审计 |
| `crates/capabilities/forge-admin-task` | 第一方核心：Jobs |
| `crates/capabilities/forge-admin-storage` | 第一方核心：本地文件 |
| `apps/forge-admin/extensions/forge-admin-orders` | 宿主业务样板（feature `orders`） |
| `apps/forge-admin/extensions/forge-admin-crm` | 宿主 CRM（feature `crm`，STANDARDS 验收） |

裁剪内置：从 host [`server/src/main.rs`](server/src/main.rs) 去掉对应 `.module(...)` 与 `Cargo.toml` 依赖。  
关掉业务扩展：`cargo run -p forge-admin-server --no-default-features`（或按需去掉 `orders` / `crm`）。

## 规范（给人 / AI）

扩展前先读仓库根目录 [`AGENTS.md`](../../AGENTS.md) 与 [`docs/STANDARDS.md`](../../docs/STANDARDS.md)。CRUD 以运行时约定为准，不依赖向导生成器。

## 如何写一个业务扩展

1. 新建 **`apps/forge-admin/extensions/forge-admin-<name>`**（业务扩展不要放进 `crates/capabilities/`），依赖 `forge-extension-api`、`forge-kernel`、按需 `forge-admin-runtime` / `forge-web` / `forge-auth`。
2. 实现 `Extension`（也是 `Module`）：提供 `manifest()` + `descriptors()`，并在 `register` 中挂接服务。
3. 根 `Cargo.toml` 加入 workspace member + `[workspace.dependencies]` path。
4. Host：`Cargo.toml` 加依赖（建议 optional + feature），`main` 里经 `ExtensionHost::register` → `preflight` → `.module(...)`；schema 由 host migrations 拥有。
5. Web：在你要交付的每个 Shell 的 registry 注册 `component_key` → 页面组件；菜单标题/路径以服务端 `MenuSeed` 为准。
6. 浏览器会话：登录下发 HttpOnly `forge_session`（`credentials: "include"`）；M2M 仍可用响应体 `token` + Bearer。

不要用代码生成器当扩展路径；直接写扩展代码。  
核心能力放 [`crates/capabilities/`](../../crates/capabilities/README.md)；业务样板参考 [`extensions/forge-admin-orders`](extensions/forge-admin-orders)。

## CI

唯一权威门禁是 [`scripts/ci.sh`](../../scripts/ci.sh)：`cargo fmt --check` → `clippy … -D warnings` → `cargo test --workspace --all-features` → ADR 依赖边（pwsh/powershell 或 bash+jq）→ 前端 lint/typecheck/build + isolation → `docker compose config` → **golden-path smoke** → shell 语法检查。

三种接入方式（同一份脚本，避免门禁漂移）：

| 平台 | 文件 |
|------|------|
| Gitee Go | `.workflow/ci.yml` |
| Jenkins（Gitee webhook / SCM 轮询） | `deploy/Jenkinsfile`（根目录有镜像入口） |
| GitHub Actions | `.github/workflows/ci.yml` |
