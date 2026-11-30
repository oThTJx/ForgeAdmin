# ADR-024：监听配置 + Ready 翻转关停

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-022 / ADR-023

## 决定

- `HttpListenConfig`（`forge-web`）：`host` + `port`；`from_env()` 读取  
  - `FORGE_HTTP_ADDR`（完整 `host:port`，优先）  
  - 或 `FORGE_HTTP_HOST` / `FORGE_HTTP_PORT`  
  - 默认 `127.0.0.1:3000`  
- `ShutdownPolicy`：启动时可选 `mark_ready_on_start`；收到停止信号后先 `ProbeGate::set_ready(false)`，再按 `pre_drain` 短暂等待，然后完成 shutdown future（Axum 开始拒新连接并排空进行中请求）。  
- `serve_with_probes` / `serve_with_probes_policy`：把探针与关停绑在一起。  
- `forge-api`：用 env 解析监听地址，改走 `serve_with_probes`（不再手动 `set_ready(true)`）。

## 不做什么

- 不把 `HttpListenConfig` 塞进 `forge-config::Validate` 强制依赖（web 可独立使用）。  
- 不做强制连接级 drain 硬超时打断（仍靠 Axum graceful；`pre_drain` 仅给 LB 摘流窗口）。  
- 不做多端口 listen 矩阵（见 ADR-010 多入口语义，另议）。

## 验收

- [x] `HttpListenConfig` 解析 IPv4 addr 单测  
- [x] `serve_with_probes` 路径：关停后 `ready == false`  
- [x] `forge-api` 支持 `FORGE_HTTP_*`  
