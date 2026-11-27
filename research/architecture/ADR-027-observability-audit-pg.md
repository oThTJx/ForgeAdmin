# ADR-027：可观测导出契约 + Postgres 审计

- **状态**：Accepted
- **日期**：2026-11-27
- **前置**：ADR-001 / ADR-019 / ADR-008
- **注**：曾误标为 ADR-026；405 切片保留 [ADR-026](./ADR-026-method-not-allowed.md)

## 决定

1. **Runtime 契约**：HTTP 通过 `AccessLogSink`；`TracingAccessLog` 发出 `tracing` 事件（`http.access`）。自有 `ObsSpan` / `ObsExporter` 在 `forge-obs`，**不**把 OTel SDK 类型拉进 Kernel/Capability。
2. **Adapter**：`forge-obs::install_fmt`；可选 feature `otel` → `install_otlp`（OTLP gRPC）。Langfuse 仍外置。
3. **Audit**：`AuditSink` 异步；`MemoryAuditLog` 默认；`forge-admin` feature `postgres` → `PgAuditLog`（表 `forge_audit`）。

## 不做什么

- 不在 Kernel 内嵌 OTel SDK / Langfuse
- 审计失败不回滚业务写（MVP：stderr 告警）

## 验收

- [x] `TracingAccessLog` + `forge-obs` fmt
- [x] `PgAuditLog` + ignored 集成测；CI 挂 Postgres
- [x] golden-path 接 tracing access + 可选 Pg audit
