# Changelog

格式大致遵循 [Keep a Changelog](https://keepachangelog.com/)。版本遵循 [SemVer](https://semver.org/)（见 [STABILITY.md](STABILITY.md)）。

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
