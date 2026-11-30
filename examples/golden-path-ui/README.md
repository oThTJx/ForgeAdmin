# golden-path-ui

**能力切片**对照 UI（Notes / Orders / Audit），不是正式产品。

正式中后台请用：[`apps/forge-admin`](../../apps/forge-admin/README.md)（`:3020` + `:5173`）。

## 运行（切片）

```bash
cargo run -p golden-path          # API → :3010
cd examples/golden-path-ui && npm install && npm run dev
```

| 用户 | 密码 | entry |
|------|------|-------|
| alice / bob / ops | 同用户名 | console-a 或 admin |
