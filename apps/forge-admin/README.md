# Forge Admin

开箱中后台产品：**Kernel crates + 编译期插件 + Ant Design Pro（ProLayout/ProTable）壳**。  
数据层仍用 Refine Provider 对接 Forge API；UI 壳不再自研布局。

## 5 分钟启动

```powershell
powershell -File scripts/start-forge-admin.ps1
```

或手动：

```bash
# 终端 1 — API（默认 :3020）
cargo run -p forge-admin-server

# 终端 2 — Web（固定 :5180，勿与 examples/golden-path-ui 的 :5173 混淆）
cd apps/forge-admin/web
npm install
npm run dev
```

浏览器打开 **http://127.0.0.1:5180**（不是 5173）  
默认账号：`admin` / `admin123`，入口 `admin`。Web 通过 `/api` 代理到 API。

> `:5173` 上的「Notes | Refine / alice」是旧演示切片 `examples/golden-path-ui`，不是本产品。

可选：`docker compose up` 仅起 API（首次编译较慢）。

健康检查：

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
