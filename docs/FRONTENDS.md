# Frontends（五套模板）

Forge Admin 的后端契约是同一套 REST + HttpOnly Cookie 会话；前端是**可替换的 Shell**。仓库现在提供五套完整前端，全部实现同一组功能（登录/验证码、动态菜单、RBAC 按钮权限、i18n、系统页、orders/CRM、Excel 导入导出、回收站、批量删除、乐观锁、通知、多标签、主题）。

## 矩阵

| # | App | 路径 | 技术栈 | 开发端口 | 视觉方向 |
|---|-----|------|--------|----------|----------|
| 1 | Ant Design Pro | `apps/forge-admin/web` | React 18 · Refine · antd 5 · ProComponents · Recharts | 5180 | 企业后台事实标准；明亮侧栏、设置抽屉、命令面板 |
| 2 | shadcn-admin | `apps/forge-admin/web-shadcn` | React 18 · Vite · Tailwind 4 · Radix/shadcn · Recharts | 5181 | shadcn 中性色 + 卡片/数据表/Sheet 表单 |
| 3 | vue-vben-admin | `apps/forge-admin/web-vben` | Vue 3 · Vite · Tailwind 4 · lucide · ECharts | 5182 | vben 5 风格；紧凑侧栏、分组导航、命令面板 |
| 4 | soybean-admin | `apps/forge-admin/web-soybean` | Vue 3 · Vite · Naive UI · Tailwind 4 · ECharts | 5183 | soybean 风格；绿色主题、卡片式仪表盘 |
| 5 | TailAdmin | `apps/forge-admin/web-tailadmin` | React 18 · Vite · Tailwind 4 · Radix · Recharts | 5184 | TailAdmin 蓝橙极简；分区侧栏、渐变状态卡 |

默认产品入口是 **Ant Design Pro**（`web`，`:5180`）；其余为同契约的替代 Shell。

后端插件归属：核心插件在 `crates/plugins/`（白名单 api/system/task/storage），宿主业务插件在 `apps/forge-admin/plugins/`；根 `plugins/` 禁止存在。见 [STANDARDS.md](STANDARDS.md)。

## Shell 自包含（刻意重复，不是共享包）

每套 Shell 在 `src/admin-core` 内自带框架无关层；Vue Shell 另带 `src/admin-vue`。**没有 `packages/` 共享运行时依赖。**

| 目录 | 内容 |
|------|------|
| `<app>/src/admin-core` | `createApiClient`（Cookie 会话/错误 envelope/幂等键/GET 合并/401 钩子）、auth、菜单树、i18n 字典、资源列定义、权限前缀、列表视图、格式化、文件/Excel 工具 |
| `<app>/src/admin-vue` | Vue 3 store（identity/menus/locale/theme/permissions）、API 客户端、异步下拉缓存、`createCrudController` |

规则：

1. **模板是独立交付物**：整个 app 目录可以单独复制、安装、构建；不得跨 app 导入，也不得依赖仓库外源码。
2. **允许重复**：`resources.ts`、i18n、auth、菜单逻辑在各 app 内是副本；改某套模板时只保证该套正确。若一次修复需要覆盖多套，按套逐个改。
3. **行为验收代替源码同步**：每套保留 `ui-check.mjs` / `ui-crud-check.mjs`；CI 额外运行 `scripts/check-frontend-isolation.sh`。
4. **资源定义是每套自己的事实来源**：`<app>/src/admin-core/resources.ts` 描述该 Shell 的列、编辑器、能力（softDelete/excel/optimisticLock/resetPassword）与 `toBody`。
5. **菜单契约**：服务端 `component_key` 必须存在于每个 Shell 的 registry（`src/registry.tsx` / `src/plugins/registry.tsx`）；未注册的菜单在该 Shell 中忽略。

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

## 质量门

```bash
pnpm lint         # 五个 Shell
pnpm typecheck    # tsc / vue-tsc
pnpm build        # 五个 Shell 生产构建

# 需要 dev-admin-stack.sh 已运行；UI_EDGE 指向 Chrome/Edge
bash scripts/check-frontend-isolation.sh
bash scripts/e2e-admin.sh
CRUD=1 bash scripts/e2e-admin.sh   # 追加真实增删改/软删/回收站/主题切换（会写测试数据）
```

E2E 截图输出到 `.dev/shots-*`（gitignored）。

## 部署

统一镜像构建脚本 `deploy/Dockerfile.web`（root context + pnpm workspace，用于可复现构建）；它只编译指定的 app，不会把其他模板的源码打进产物。每套 Shell 一个 compose 服务：

```bash
docker compose up -d --build
# web :5180 · shadcn :5181 · vben :5182 · soybean :5183 · tailadmin :5184 · api :3020
```

nginx 模板：`deploy/nginx-spa.conf`（CSP、`/api/` → `api:3020`、SPA fallback、20m body）。

## 新增一套 Shell

1. 从最接近的模板复制整个 app 目录（包括 `src/admin-core`；Vue 加 `src/admin-vue`），改包名/端口/`vite.config.ts` 的 app 内别名。
2. 实现布局 + registry（覆盖 `KNOWN_KEYS` 的全部 `component_key`）。
3. 保留一套 `ui-check.mjs` / `ui-crud-check.mjs`，并跑 `scripts/check-frontend-isolation.sh`。
4. 在 `deploy/compose.yml` 增加服务，在 `docs/FRONTENDS.md` 登记端口与栈；该 app 仍应能脱离仓库单独安装构建。
