# golden-path-ui

Forge 黄金路径的 **Refine 管理后台**（看得见的 Admin）。

## 运行

终端 1 — 后端：

```bash
cargo run -p golden-path
```

终端 2 — 前端：

```bash
cd examples/golden-path-ui
npm install
npm run dev
```

浏览器打开：http://127.0.0.1:5173

默认 API：`http://127.0.0.1:3010`（可用 `VITE_API_URL` 覆盖）。

## 试用账号

| 用户 | 密码 | entry | 效果 |
|------|------|-------|------|
| alice | alice | console-a | 仅见 `site=east` notes/orders |
| bob | bob | console-a | west 只读 |
| ops | ops | admin | 全量 + Audit |

## 页面

- Notes / Orders：列表、新建、编辑、详情、删除
- Audit：写操作审计（需 `audit.read`，示例仅 ops）
