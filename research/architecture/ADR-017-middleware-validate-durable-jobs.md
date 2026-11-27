# ADR-017：Middleware + ValidatedJson + 可持久化 JobQueue

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-005 / ADR-011 / ADR-016

## 决定

### 1. Web Middleware（洋葱模型）

- `Middleware` + `Next`：层可调用 `next.run(env)` 或短路返回。  
- `Router::layer` 按添加顺序由外到内执行。  
- `RequestEnv.extensions` 存放类型化请求附件；内置 `RequestIdMiddleware`。

### 2. 请求校验

- `RequestValidate` + `ValidatedJson<T>`：反序列化后跑校验，失败 → `400 BadRequest`。  
- `rules::{required_str, max_len, collect}` 手写规则助手；**不**绑 validator 宏生态（另 ADR）。

### 3. Jobs 持久化队列

- `JobQueue` trait：`enqueue` / `dequeue` / `len`。  
- `MemoryJobQueue`（默认）+ `FileJobQueue`（JSON 文件，进程重启可恢复）。  
- Postgres 队列另 ADR；本切片证明契约可换实现。

## 不做什么

- Tower Service 兼容层、全站 CORS/压缩全家桶  
- derive 宏校验 / JSON Schema 联动 OpenAPI  
- 分布式锁 / 多进程 File 队列  

## 验收

- [x] Middleware 执行与短路单测  
- [x] ValidatedJson 拒空 / 接纳合法输入  
- [x] FileJobQueue 重启后仍可 drain  
- [x] `forge-api` 挂 RequestId + ValidatedJson  
