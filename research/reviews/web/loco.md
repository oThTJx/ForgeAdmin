# 审查报告：Loco

| 字段 | 值 |
|------|----|
| 路径 | `references/web/loco` |
| HEAD | `0fce092` |
| 远程 | `git@github.com:loco-rs/loco.git` |
| 许可证 | Apache-2.0 |
| 领域 | Web 全栈 / 快速开发框架（Rust） |
| 日期 | 2026-11-26 |

## 1. 定位

Loco 是 **Rust 侧「约定优于配置」的全栈后端框架**：在 Axum +（可选）SeaORM 之上封装 boot、配置、中间件、Worker、Mailer、Storage、Cache、CLI。

- **解决**：如何把基础设施装进统一生命周期，并保留向下逃逸到 Axum 的能力。
- **不解决**：声明式 Admin Resource、Agent Runtime、前端 Provider。
- **样本价值**：Round-1 中唯一「Rust 实现的快速开发底座」主样本；研究其封装方式，**不等于**选定 Axum/SeaORM 为最终栈。

## 2. 模块边界（证据）

`src/` 主要分区（摘录）：

| 模块 | 职责 |
|------|------|
| `app.rs` | `AppContext`、`Hooks`、`Initializer` |
| `boot.rs` | `StartMode`、`create_context`、`create_app`、`run_app` |
| `controller/` | 路由组装、中间件、extractor |
| `bgworker/` | `QueueProvider` + PG/SQLite/Redis/Noop |
| `config/` | YAML 配置分域（db/queue/cache/…） |
| `auth/`、`cache/`、`storage/`、`mailer/`、`scheduler/` | 基础设施适配 |
| `testing/` | 请求/DB 测试辅助 |

依赖方向清晰：**应用实现 `Hooks` → boot 组装 `AppContext` → 路由挂在 Axum Router**。业务不直接依赖各 driver 细节。

## 3. 核心调用链：Boot → 请求就绪

### 3.1 上下文组装

`boot.rs` → `create_context`：按配置连接 DB / mailer / queue / cache / storage，再调用 `H::after_context`。

```389:449:references/web/loco/src/boot.rs
pub async fn create_context<H: Hooks>(
    environment: &Environment,
    config: Config,
) -> Result<AppContext> {
    // ...
    #[cfg(feature = "with-db")]
    let db = db::connect(&config.database).await?;
    // ...
    let queue_provider = bgworker::create_queue_provider(&config).await?;
    // ...
    let storage = storage::create_storage_provider(&config)?;
    let ctx = AppContext { /* environment, db, queue, storage, cache, config, mailer, shared_store */ };
    H::after_context(ctx).await
}
```

`AppContext` 字段（共享依赖容器，非 Laravel 式 IoC）：

```260:278:references/web/loco/src/app.rs
pub struct AppContext {
    pub environment: Environment,
    #[cfg(feature = "with-db")]
    pub db: DatabaseConnection,
    pub queue_provider: Option<Arc<bgworker::Queue>>,
    pub config: Config,
    #[cfg(feature = "mailer")]
    pub mailer: Option<EmailSender>,
    pub storage: Arc<Storage>,
    pub cache: Arc<cache::Cache>,
    pub shared_store: Arc<SharedStore>,
}
```

要点：`#[non_exhaustive]` + `AppContextBuilder` / `into_builder()`，避免外部 struct update 在加字段时破坏兼容（`app.rs` 文档注释明确说明）。

### 3.2 按模式组装进程

`StartMode` 区分 Server / Worker / Scheduler 组合（`boot.rs` 41–63 行）。`run_app` 先 `before_run` + `Initializer`，再按 mode 决定是否 `setup_routes` / `register_workers`（492–562 行）。

**启示**：底座应把「进程角色」一等公民化，而不是默认一个二进制塞满所有子系统。

### 3.3 请求路径（框架层）

Handler 仍是 Axum：通过 `State<AppContext>` + extractor。Loco 贡献的是 **boot 与默认中间件栈**，不是替换 Axum 的 DI 模型。对比 FastAPI 的 `Depends` 图，Loco 的「依赖」更接近 **显式共享状态**，而非函数签名自动注入图。

## 4. 扩展机制

| 机制 | 位置 | 作用 |
|------|------|------|
| `Hooks` | `app.rs` | 应用主扩展点：boot、routes、workers、tasks、seed… |
| `Initializer` | `app.rs` / boot | 可插拔启动插件，`before_run` / `after_routes` |
| `QueueProvider` | `bgworker/mod.rs` | 队列后端对象安全 trait |
| feature flags | Cargo | `with-db`、`mailer`、`auth_session` 等裁剪 |

`QueueProvider::enqueue` / `enqueue_batch` / `enqueue_unique`（`bgworker/mod.rs` 179–245）：默认 batch 非原子，PG/Redis 覆盖为事务/`MULTI`——**接口契约写在 trait 文档里**，质量信号强。

## 5. 测试与工程

- `src` 内 `#\[test\]` / `#\[tokio::test\]` 量级约 **667** 处（粗测）
- `tests/controller/` 覆盖 session、middleware、oauth、jwt 等
- CI：`.github/workflows/loco-rs-ci.yml` 等多条流水线；有 `deny.toml`、clippy/rustfmt

## 6. 维度评分（Web 领域内）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 17/20 | Hooks + AppContext + StartMode 边界清楚 |
| 核心实现 | 16/20 | boot/queue 契约完整；请求层仍依赖 Axum 生态熟练度 |
| 测试质量 | 13/15 | 集成测与测试辅助齐全 |
| 安全性 | 11/15 | 有 auth/session/secure headers；非 Admin RBAC 框架 |
| 扩展能力 | 8/10 | Hooks/Initializer/Provider 够用；无 Nest 式 Module DI |
| 工程质量 | 9/10 | CI、features、deny 到位 |
| 文档质量 | 4/5 | loco.rs 文档与 AGENTS.md |
| 可维护性 | 4/5 | 模块大但分区可读；`#\[non_exhaustive\]` 有演进意识 |
| **合计** | **82/100** | |

## 7. 对 Rust 底座的启示（研究结论，非选型）

**值得吸收的思想**

1. **Boot 管道**：config → context → converge(migrations/queue) → routes/workers  
2. **共享依赖容器**（AppContext）+ 逃逸到底层 HTTP 框架  
3. **Worker 后端 trait + 原子性契约写进文档**  
4. **进程角色（StartMode）与功能开关（features）分离**

**应保持独立、勿塞进同一 crate 的**

- Admin 声明式 Resource / Form Schema  
- Agent Runtime / Checkpointer  

**刻意不学 / 需警惕**

- 过度绑定单一 ORM/HTTP 生态（研究时记下耦合点，Round-1 结束再决定是否接受）  
- 用「大 Context 结构体」替代真正的请求级 DI（与 FastAPI 对照）

## 8. 待深入

- [ ] `controller/middleware` 默认栈顺序与可配置性  
- [ ] `loco-gen` 代码生成与业务耦合度  
- [ ] Auth（JWT / session）与权限模型深度  
- [ ] 与 Cot（自带 Admin）的边界对照
