# Frontends（五套模板）

Forge Admin 的后端契约是同一套 REST + HttpOnly Cookie 会话；前端是**可替换的 Shell**。仓库提供五套完整前端，全部实现同一组功能（登录/验证码、动态菜单、RBAC 按钮权限、i18n、系统页、orders/CRM、Excel 导入导出、回收站、批量删除、乐观锁、通知、多标签、主题）。

## 矩阵

| # | App | 路径 | 技术栈 | 开发端口 | 视觉方向 |
|---|-----|------|--------|----------|----------|
| 1 | Ant Design Pro | `apps/forge-admin/web` | React 18 · Refine · antd 5 · ProComponents · Recharts | 5180 | 企业后台事实标准；明亮侧栏、设置抽屉、命令面板 |
| 2 | shadcn-admin | `apps/forge-admin/web-shadcn` | React 18 · Vite · Tailwind 4 · Radix/shadcn · Recharts | 5181 | shadcn 中性色 + 卡片/数据表/Sheet 表单 |
| 3 | vue-vben-admin | `apps/forge-admin/web-vben` | Vue 3 · Vite · Tailwind 4 · lucide · ECharts | 5182 | vben 5 风格；紧凑侧栏、分组导航、命令面板 |
| 4 | soybean-admin | `apps/forge-admin/web-soybean` | Vue 3 · Vite · Naive UI · Tailwind 4 · ECharts | 5183 | soybean 风格；绿色主题、卡片式仪表盘 |
| 5 | TailAdmin | `apps/forge-admin/web-tailadmin` | React 18 · Vite · Tailwind 4 · Radix · Recharts | 5184 | TailAdmin 蓝橙极简；分区侧栏、渐变状态卡 |

默认产品入口是 **Ant Design Pro**（`web`，`:5180`）；其余为同契约的替代 Shell。

后端归属：核心能力模块在 `crates/capabilities/`（system/task/storage），宿主业务扩展在 `apps/forge-admin/extensions/`；任何 `plugins/` 路径禁止存在。见 [STANDARDS.md](STANDARDS.md)。

## 共享 Admin SDK + 独立 Shell 构建

Admin 运行时不再在每个 Shell 内复制。权威源在 `packages/`：

| 包 | 职责 |
|----|------|
| `@forge/admin-spec` | 由后端导出的 `admin-schema.json` 生成类型与 `ADMIN_SCHEMA_CHECKSUM` |
| `@forge/admin-core` | HTTP 客户端、鉴权、菜单树、资源定义、i18n、能力探测、saved views |
| `@forge/admin-react` | Refine data/auth/access providers + React hooks/context |
| `@forge/admin-vue` | Vue 插件 / composables（身份、菜单、locale、CRUD） |

每套 Shell **独立构建、独立视觉**，但 **直接依赖** 上述包（禁止本地 `src/admin-core` / `src/admin-vue` 副本，禁止兼容性 re-export / 路径别名转发）。

规则：

1. **Shell 只保留外观与页面**：布局、主题 token、组件 registry、自定义页。业务契约（资源列、i18n、API 客户端）改共享包。
2. **禁止跨 app 导入**：不得 `import` 另一套 `apps/forge-admin/web*`。
3. **schema checksum**：每个 Shell 的 `src/shell/manifest.ts` 必须导出 `schemaChecksum: ADMIN_SCHEMA_CHECKSUM`；CI 在 artifact 漂移或 manifest 未接线时失败。
4. **菜单契约**：服务端 `component_key` 必须存在于**每个** Shell 的 registry；未注册的菜单在该 Shell 中忽略，但一致性门禁要求全量覆盖。
5. **验收**：`node scripts/check-admin-frontends.mjs` + `bash scripts/check-frontend-isolation.sh`；每套可保留 `ui-check.mjs` / `ui-crud-check.mjs`。

## 本地开发

```bash
pnpm install
# 一次性：Postgres(55432) + API(3020) + 五个 Vite dev server(5180-5184)
PG_BIN=/d/software/PostgreSQL/bin bash scripts/dev-admin-stack.sh
```

单独启动：

```bash
pnpm dev            # web        :5180
pnpm dev:shadcn     # shadcn     :5181
pnpm dev:vben       # vben       :5182
pnpm dev:soybean    # soybean    :5183
pnpm dev:tailadmin  # tailadmin  :5184
```

登录：`admin` / `FORGE_ADMIN_PASSWORD`（dev stack 默认 `Admin12345`，`FORGE_CAPTCHA=off`）。

更新 Admin schema 类型：

```bash
cargo run -p forge-admin-server --bin export-admin-schema --features orders,crm -- packages/admin-spec/admin-schema.json
pnpm generate:admin-spec
```

## 质量门

```bash
pnpm lint
pnpm typecheck
pnpm build
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-frontend-isolation.ps1   # or bash scripts/check-frontend-isolation.sh

# 需要 dev-admin-stack.sh 已运行；UI_EDGE 指向 Chrome/Edge
bash scripts/e2e-admin.sh
CRUD=1 bash scripts/e2e-admin.sh
```

E2E 截图输出到 `.dev/shots-*`（gitignored）。

## 部署

统一镜像构建脚本 `deploy/Dockerfile.web`（root context + pnpm workspace）；它只编译指定的 app。每套 Shell 一个 compose 服务：

```bash
docker compose up -d --build
# web :5180 · shadcn :5181 · vben :5182 · soybean :5183 · tailadmin :5184 · api :3020
```

nginx 模板：`deploy/nginx-spa.conf`（CSP、`/api/` → `api:3020`、SPA fallback、20m body）。

## 新增一套 Shell

1. 从最接近的模板复制 app 目录，改包名/端口/`vite.config.ts`。
2. 依赖 `@forge/admin-spec` + `@forge/admin-core` +（React）`@forge/admin-react` 或（Vue）`@forge/admin-vue`。
3. 实现布局 + registry（覆盖全部服务端 `component_key`）+ `src/shell/manifest.ts`。
4. 跑 `node scripts/check-admin-frontends.mjs` 与 `scripts/check-frontend-isolation.sh`。
5. 在 `deploy/compose.yml` 与本文档登记端口与栈。
