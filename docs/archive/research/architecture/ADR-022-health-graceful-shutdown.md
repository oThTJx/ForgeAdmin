# ADR-022：Health / Ready + Axum 优雅关停

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-004 / ADR-005 / ADR-021

## 决定

- `forge-web` 提供进程探针契约：`HealthReport` / `ReadyReport` / `ProbeGate`（live + ready 原子标志）。  
- Liveness：`ProbeGate::liveness()` → JSON；`Down` 时 HTTP 503。  
- Readiness：`ProbeGate::readiness()` → `{ "ready": bool }`；未就绪 HTTP 503。  
- `forge-web-axum::serve` / `serve_with_shutdown`：绑定地址、fallback 到 forge handler，并在 shutdown future（默认 Ctrl-C）完成后优雅退出。  
- `forge-api`：注册 `/health`、`/ready`，启动后 `set_ready(true)`，改用 `serve`。

## 不做什么

- 不把 `forge-lifecycle::ApplicationState` 硬编码进 `forge-web`（避免 Kernel→Web 反向耦合；业务可自行桥接）。  
- 不做 K8s 专用注解 / 多探针注册表 DSL。  
- 不做强制 drain 超时策略（留给后续 Ops ADR）。

## 验收

- [x] `HealthReport::from_checks` 取最差状态单测  
- [x] `ProbeGate` live/ready 单测  
- [x] `serve_with_shutdown` 收到信号后退出  
- [x] `forge-api` 暴露 `/health` `/ready` 并用优雅关停  
