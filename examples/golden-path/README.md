# Golden path

登录 → notes CRUD → 字段/数据权限 → Refine Provider。这是 **time-to-first-CRUD** 的验收样例。

## 30 秒跑通

```bash
cargo run -p golden-path
```

默认 `http://127.0.0.1:3010`（可用 `FORGE_HTTP_HOST` / `FORGE_HTTP_PORT`）。

```bash
# 登录（notes 要求 entry=console-a|admin）
curl -s -X POST http://127.0.0.1:3010/auth/login \
  -H "content-type: application/json" \
  -d '{"username":"alice","password":"alice","entry":"console-a"}'

# 列表（把 TOKEN 换成上一步返回）
curl -s "http://127.0.0.1:3010/admin/notes?_start=0&_end=10&_sort=title&_order=asc" \
  -H "Authorization: Bearer TOKEN"
curl -s "http://127.0.0.1:3010/admin/orders?title=East%20order" \
  -H "Authorization: Bearer TOKEN"
# OpenAPI
curl -s http://127.0.0.1:3010/openapi.json | head

# 创建
curl -s -X POST http://127.0.0.1:3010/admin/notes \
  -H "Authorization: Bearer TOKEN" -H "content-type: application/json" \
  -d '{"data":{"owner_id":"alice","title":"from curl","site":"east","published":false}}'

# 审计（写操作后；需要 audit.read，示例中仅 ops 有）
OPS_TOKEN=$(curl -s -X POST http://127.0.0.1:3010/auth/login \
  -H "content-type: application/json" \
  -d '{"username":"ops","password":"ops","entry":"admin"}' | sed -E 's/.*"token":"([^"]+)".*/\1/')
curl -s "http://127.0.0.1:3010/admin/audit?limit=20" \
  -H "Authorization: Bearer $OPS_TOKEN"
```

账号：`ops` / `alice` / `bob`（密码同名）。`alice` 只能看见 `site=east`。

## 生成更多 Resource

```bash
cargo run -p forge-cli -- generate resource Product --fields title:text,price:int,owner_id:text,site:text --out examples/golden-path
# 按打印的 Next steps 接到 main.rs（register + mount_resource_crud）
```

`orders` 已是生成物示例：`src/resources/orders.rs` + `migrations/0001_orders.sql` + `refine/orders.ts`。

## Postgres（Scope → SQL）

```bash
FORGE_DATABASE_URL=postgres://user:pass@localhost/forge \
  cargo run -p golden-path --features postgres
```

## 管理后台（看得见的 UI）

```bash
# 终端 1
cargo run -p golden-path

# 终端 2
cd examples/golden-path/ui
npm install
npm run dev
```

浏览器打开 http://127.0.0.1:5173 。详情见 [`ui/README.md`](./ui/README.md)。产品 UI 在 `apps/forge-admin/web`（`:5180`），不要混用。

Provider 样例仍见 [`refine-provider.ts`](./refine-provider.ts)（UI 内有增强版分页/排序）。

## 脚手架

```bash
cargo run -p forge-cli -- new app my-admin
cargo run -p forge-cli -- generate resource Product --fields title:text,price:int --out apps/my-admin --wire
```
