# ADR-019：AccessLog Middleware + Worker run_loop

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-017 / ADR-018

## 决定

### 1. AccessLogMiddleware

- 在洋葱栈返回后记录：`method` / `path` / `status` / `duration` / 可选 `request_id`。  
- `AccessLogSink` 可插拔；默认 `StderrAccessLog`。  
- 与 `RequestIdMiddleware` 组合时，从 `extensions` 读取 `RequestId`。

### 2. JobWorker::run_loop

- 持续 `run_once`；队列空则 `sleep(idle)`；根 `Cancellation` 结束循环。  
- 适合 CLI / 守护进程；**不**内嵌 cron 调度。

## 不做什么

- 多队列竞争消费、延迟唤醒（LISTEN/NOTIFY）

## 后续（已落地）

- `TracingAccessLog` → `tracing` 事件；`forge-obs` 安装 fmt / 可选 OTLP（见 [ADR-027](./ADR-027-observability-audit-pg.md)）

## 验收

- [x] AccessLog 单测：handler 返回后 sink 收到正确 status  
- [x] run_loop：入队后处理，cancel 后退出  
- [x] `forge-api` 挂 AccessLog（stderr）  
