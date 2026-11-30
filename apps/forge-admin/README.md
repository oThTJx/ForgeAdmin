# Forge Admin

开箱中后台产品：**Kernel crates + 编译期插件 + Ant Design Pro（ProLayout/ProTable）壳**。  
数据层仍用 Refine Provider 对接 Forge API；UI 壳不再自研布局。

## 5 分钟启动

```powershell
powershell -File scripts/start-forge-admin.ps1
```

或手动：

```bash
# 0) 首次：起 Postgres（:5432）
docker compose up -d

# 终端 1 — API（默认 :3020；必须提供 Postgres 连接串）
FORGE_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5432/forge \
  cargo run -p forge-admin-server

# 终端 2 — Web（固定 :5180，勿与 examples/golden-path-ui 的 :5173 混淆）
cd apps/forge-admin/web
npm install
npm run dev
```

浏览器打开 **http://127.0.0.1:5180**（不是 5173）  
默认账号：`admin` / `admin123`（种子口令，可用 `FORGE_ADMIN_PASSWORD` 覆盖），入口 `admin`。Web 通过 `/api` 代理到 API。

> `:5173` 上的「Notes | Refine / alice」是旧演示切片 `examples/golden-path-ui`，不是本产品。

> **持久化**：产品 host 使用 Postgres（`FORGE_DATABASE_URL` 必填）：用户、会话、角色、菜单、部门、字典、参数、登录日志、用户扩展、审计、任务队列均落库；启动时自动建表并幂等种子 admin。宿主启动 `JobWorker` 消费 `PgJobQueue`，并按 UTC cron 触发定时任务；定时任务持久化在 `forge_job_schedules`，可在任务页增删改（示范 `demo.echo` 每分钟），并查看已注册任务与死信。

> **部署安全默认**：CORS 默认关闭，跨域需显式配置允许源；登录限流默认按连接对端地址计桶，放在反向代理后请设置 `FORGE_TRUST_FORWARDED=1`（且确保代理覆盖 `X-Forwarded-For`）；上线前务必用 `FORGE_ADMIN_PASSWORD` 覆盖种子口令。

> **可观测**：默认输出 `tracing` 到 stderr。以 `cargo run -p forge-admin-server --features otel` 构建并设置 `FORGE_OTLP_ENDPOINT=http://127.0.0.1:4317` 即导出 OTLP（gRPC）；接入 Langfuse/Tempo/Jaeger 等外部系统。

> **文件存储**：字节落 `FORGE_STORAGE_DIR`（默认 `./data/files`），元数据落 `forge_files`。上传受 `FORGE_MAX_UPLOAD_BYTES`（默认 10 MiB）与 `FORGE_UPLOAD_EXTS`（逗号分隔扩展名白名单）限制；列表/下载按上传者 + `storage.access.all` 范围过滤。

接口类型：API 运行后执行 `npm run types:api`（读取 `http://127.0.0.1:3020/openapi.json`）生成 `src/api-types.ts`。

健康检查：
- 存活：`GET /health`（进程存活即 200）。
- 就绪：`GET /ready`（对数据库 `SELECT 1`；不可用返回 503）。
- 退出：收到 Ctrl-C / SIGTERM 后停止接收请求、取消后台 worker 与调度、执行模块 shutdown（10s 上限）。

```powershell
powershell -File scripts/smoke-forge-admin.ps1
```

## 仓库怎么拼

| 路径 | 角色 |
|------|------|
| `apps/forge-admin/server` | Host：DI、中间件、`.module(...)` 组装 |
| `apps/forge-admin/web` | 壳：登录布局；`componentKey → 页面` |
| `crates/forge-plugin-api` | 插件契约：`AdminPluginBag` 合并袋 |
| `crates/forge-plugin-system` | 必选：用户/角色/菜单/部门/字典/参数/会话/审计 |
| `crates/forge-plugin-task` | 可选：Jobs |
| `crates/forge-plugin-storage` | 可选：本地文件 |
| `crates/forge-plugin-orders` | 示范业务插件（手写，非生成器） |

裁剪：从 host [`server/src/main.rs`](server/src/main.rs) 去掉对应 `.module(...)` 与 `Cargo.toml` 依赖即可。

## 如何写一个业务插件（给人 / AI）

1. 新建 `crates/forge-plugin-<name>`，依赖 `forge-plugin-api`、`forge-module`、按需 `forge-admin` / `forge-web` / `forge-auth`。
2. 实现 `Module`；在 `register` 里调用 `merge_admin_bag`，往袋里 **append**：
   - `push_permissions` / `push_menus` / `push_resource` / `merge_router` / `push_migration`
3. Host：`Cargo.toml` 加依赖，`main` 里 `.module(YourPlugin)`。
4. Web：在 `web/src/plugins/registry.tsx` 注册 `component_key` → 页面组件；菜单标题/路径以服务端 `MenuSeed` 为准。

不要用代码生成器当扩展路径；直接写插件代码。

参考样板：[`crates/forge-plugin-orders`](../../crates/forge-plugin-orders)。
