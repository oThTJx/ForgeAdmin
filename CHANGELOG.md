# Changelog

格式大致遵循 [Keep a Changelog](https://keepachangelog.com/)。版本遵循 [SemVer](https://semver.org/)（见 [STABILITY.md](STABILITY.md)）。

## [Unreleased]

### Security

- Admin 审计读取需 `audit.read`，并按资源访问 / record scope / 字段投影过滤
- 写路径执行字段权限（拒绝 mass assignment）；PATCH/PUT 基于未投影行合并，不再抹掉隐藏列
- 登录 `entry` 必须落在用户 `allowed_entries`（不可客户端自选提权）
- PG 行解码按 `INT2/INT4/NUMERIC/UUID/TIMESTAMPTZ` 等分类型读取
- Internal/DI 错误对客户端脱敏；golden-path 登录路由挂限流

### Reliability

- Jobs：`FnJobActorValidator` 可对照目录重校验；PG 队列 lease + 退避 + 死信表
- Migration：PG advisory lock + DDL/版本同事务（尽力）
- 内存事务：generation 冲突时拒绝后提交，避免整表覆盖丢写
- Shutdown：模块 hook 先于 DI shut_down；强制清理带二次超时
- Cancel / ShutdownCoordinator：subscribe-before-check，避免丢通知挂死

### Fixed

- Query `?limit=20` 数值/布尔强制转换；百分号解码
- golden-path 默认监听 `3010`（与 README 一致）
- CI：clippy `-D warnings`、dep-edges、`--all-features`

## [0.1.0] — 2026-11-27

### Added

- Kernel：DI / Lifecycle / Module / Config / Context
- Capabilities：Web、Data、Auth、Admin、Agent、Jobs
- Adapters：Axum、Postgres、可选 OTLP（`forge-obs`）
- CLI：`forge new app`、`forge generate resource`
- 黄金路径 `golden-path`：Auth + Refine CRUD + Access + Audit + OpenAPI
- Admin：Scope→SQL、字段权限、写审计（内存 / `PgAuditLog`）、list 分页过滤排序、Entry 闸
- Jobs：`PgJobQueue`、`JobActor` 发起人快照
- CI：fmt / test / Postgres 集成测 / dep-edges

### Notes

- `0.1` 为快速开发底座首个可演示版本；API 稳定性分级见 `STABILITY.md`。
