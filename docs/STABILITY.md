# API 稳定性（0.1）

当前版本：`0.1.x`（SemVer）。在 `1.0.0` 之前，**次要版本也可能破坏 public API**；破坏会写入 `CHANGELOG.md`。

| 分级 | 含义 | 示例 |
|------|------|------|
| **stable-intent** | 0.1 起尽量保持形状；破坏需 ADR + CHANGELOG | `AdminPolicy` 四维、`Executor`、`Router`/`HandlerFn`、错误 envelope `code` |
| **experimental** | 可随时改 | `forge-agent` Planner、`forge-obs` OTLP、OpenAPI 字段细节、CLI 生成模板 |
| **adapter** | 随上游库升级 | `forge-web-axum`、`forge-data-postgres`、sqlx/axum 版本 |

消费建议：业务依赖 Capability 契约，不要依赖 Adapter 内部类型；用伞形 `forge` feature 裁剪。
