# Frontend（Forge Admin 产品 UI）

`apps/forge-admin` 是独立产品。前端是**单一** Ant Design Pro SPA（`:5180`），与同一套 REST + HttpOnly Cookie 会话契约对接。

功能覆盖：登录/验证码、动态菜单、RBAC 按钮权限、i18n、系统页、orders/CRM、字段级筛选、带筛选条件的保存视图、Excel 导入导出、回收站、批量删除、乐观锁、通知、多标签、主题。

## 产品前端布局

```text
apps/forge-admin/web/          # 唯一前端 package
  src/
    spec/                      # Admin 契约：admin-schema.json + 生成类型
    admin/                     # Admin 运行时：HTTP/鉴权/资源/i18n + React 适配
      react/                   # Refine providers / hooks
    pages/ layout/ shell/ ...  # UI（Ant Design Pro）
```

| 层 | 路径 | 职责 |
|----|------|------|
| 契约 | `src/spec` | 后端导出的 `admin-schema.json`、`ADMIN_SCHEMA_CHECKSUM`、生成类型 |
| 运行时 | `src/admin` | HTTP 客户端、鉴权、菜单、资源定义、i18n、saved views |
| React 适配 | `src/admin/react` | Refine data/auth/access providers + hooks |
| UI | `src/pages` 等 | 布局、主题、registry、页面 |

导入使用产品内别名：`@/spec`、`@/admin`、`@/admin/react`。禁止根目录 `packages/`，禁止再引入 `@forge/admin-*` workspace 包。

后端归属：全部 Module 在 `crates/modules/forge-module-*`（id `forge.module.*`）；Admin 只是 Profile 宿主。任何 `plugins/` / `extensions/` / `capabilities/` 路径禁止存在。见 [STANDARDS.md](STANDARDS.md)。

规则：

1. **内部分层**：契约 / 运行时 / UI 分目录；不要把资源定义、i18n、HTTP 客户端散落到页面文件里重复实现。
2. **schema checksum**：`src/shell/manifest.ts` 必须导出 `schemaChecksum: ADMIN_SCHEMA_CHECKSUM`。
3. **菜单契约**：服务端 `component_key` 必须存在于 `src/registry.tsx`。
4. **验收**：`node scripts/check-admin-frontends.mjs` + `scripts/check-frontend-isolation.sh`；可保留 `ui-check.mjs` / `ui-crud-check.mjs`。

## 本地开发

```bash
pnpm install
# 一次性：Postgres(55432) + API(3020) + Vite(:5180)
PG_BIN=/d/software/PostgreSQL/bin bash scripts/dev-admin-stack.sh
```

单独启动：

```bash
pnpm dev            # web :5180
```

登录：`admin` / `FORGE_ADMIN_PASSWORD`（dev stack 默认 `Admin12345`，`FORGE_CAPTCHA=off`）。

更新 Admin schema 类型：

```bash
cargo run -p forge-admin-server --bin export-admin-schema --features orders,crm -- apps/forge-admin/web/src/spec/admin-schema.json
pnpm generate:admin-spec
```

## 质量门

```bash
pnpm lint
pnpm typecheck
pnpm test
pnpm build
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-frontend-isolation.ps1   # or bash scripts/check-frontend-isolation.sh

# 需要 dev-admin-stack.sh 已运行；UI_EDGE 指向 Chrome/Edge
bash scripts/e2e-admin.sh
CRUD=1 bash scripts/e2e-admin.sh
```

E2E 截图输出到 `.dev/shots-*`（gitignored）。

## 部署

```bash
docker compose up -d --build
# web :5180 · api :3020
```

镜像：`deploy/Dockerfile.web`；nginx：`deploy/nginx-spa.conf`（CSP、`/api/` → `api:3020`、SPA fallback、20m body）。
