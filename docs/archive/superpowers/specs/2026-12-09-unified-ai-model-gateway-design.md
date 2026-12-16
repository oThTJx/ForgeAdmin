> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge 统一多模型网关设计

**Date:** 2026-12-09  
**Status:** Proposed  
**Scope:** 模型供应商、模型部署、协议适配、RouteKey、提示词、凭证池、限流、调用账本与 Admin 运维面

## 1. 摘要

Forge 需要为所有 AI 调用提供一个稳定入口，而不是让每个业务模块自行封装
OpenAI、Anthropic 或厂商 SDK。业务代码只声明要做什么：

```rust
gateway.invoke(
    CallContext::new(request_id, trace_id),
    ModelInvocation::new(
        "support.reply",
        ModelRequest::chat(prompt("support.reply.answer", vars)),
    ),
).await?;
```

其中 `support.reply` 是稳定的 `RouteKey`。模型、供应商、协议、密钥、
参数、提示词版本、预算、限流和故障转移都由统一模型网关解析。业务代码不
引用厂商名或上游模型名。

该能力作为 Forge 的一等可选 Module
`forge.module.ai` 落地，跨模块契约放在
`forge-module-ai-api`，协议与执行引擎继续放在 `forge-model`，具体 HTTP
协议适配器放在 `crates/adapters/forge-model-providers`。模块通过
Contribution 提供菜单、权限、路由、迁移与 Admin 资源；宿主只负责类型化
服务构造和装配。

## 2. 为什么现在做

当前实现已经建立了几个正确基础：

- 业务调用按 `Purpose` 选择模型，而不是写死厂商模型名；
- 模型声明 tools、JSON Schema、vision、streaming、上下文与价格；
- 路由支持 fallback、预算检查、重试和基础熔断；
- AI 密钥已可从 Integrations vault 热替换。

但它还不足以承载真实多项目、多供应商和多媒体工作负载：

- 只有 OpenAI Chat Completions 协议，没有 OpenAI Responses 与 Anthropic
  Messages；
- `Purpose` 是封闭枚举，任何新用途都要改底座，无法表达项目自己的稳定场景；
- 一个供应商只能有一个 key，没有凭证池、健康状态、冷却或配额；
- 限流主要依赖一次 429 重试，没有准入、RPM/TPM、并发、Retry-After 和
  多实例语义；
- 没有规范化 embedding、rerank、image、audio、video、realtime、translation；
- 没有统一提示词版本、变量校验、发布与精确调用记录；
- 没有真正的生产调用账本；
- AI 菜单与权限归 `integrations`，配置 HTTP 与供应商组装仍在 Admin host
  wiring，不符合 Module 所有权；
- 宿主中的 `VaultPreferProvider` 把“一个 provider 一个 key”固化进了运行时。

## 3. 目标

1. 所有业务 AI 调用通过同一个 `AiGateway` 表面；普通请求统一走
   `invoke`，媒体任务与 Realtime 使用同一 Gateway 的生命周期方法。
2. 业务只使用 `RouteKey`，不感知供应商、协议与上游模型。
3. Route 可以按项目自由新增，不需要修改核心枚举或网关代码。
4. 同一 Forge 实例可以同时配置多个供应商、多个模型和同一供应商的多组凭证。
5. 供应商支持多协议；同一供应商的不同 Operation 可以使用不同协议和端点。
6. 覆盖 chat、embedding、rerank、translation、image、speech-to-text、
   text-to-speech、realtime、video 等操作。
7. 提示词统一版本化、发布、绑定 Route、严格变量渲染并可审计。
8. 路由只选择满足 Operation 与能力要求的候选，不允许静默降级。
9. 凭证选择、限流、冷却、重试、fallback、预算与取消均有确定性规则。
10. 每次调用留下不含密钥的统一账本，可追踪 Route、提示词版本、模型部署、
    凭证、token/媒体用量、成本和失败链。
11. 业务模块只需要依赖 `forge-module-ai-api`，不依赖供应商实现。
12. 特殊协议可以新增编译期 Adapter，但不引入动态代码加载或 Extension 体系。
13. 控制面变更通过不可变版本快照生效，已开始调用不受半更新配置影响。
14. 成本按 Operation 的强类型 BillingScheme 计算，预算与业务事务分离。

## 4. 非目标

- 不把 Forge 做成公开的 OpenAI-compatible 代理服务。
- 不内嵌 LiteLLM、Langfuse、Temporal、独立向量数据库或第二个 HTTP 框架。
- 不允许业务代码通过 UI 注入代码、脚本或任意 HTTP 请求绕过网关。
- 不把 Route、Prompt、Provider、Model 升格为 Forge 顶层架构名词。
- 不复活 `Extension*`、`plugins/`、`capabilities/` 或运行时插件热加载。
- V1 不实现跨租户共享敏感提示词、自动学习路由或无审计的模型自动切换。
- V1 不实现“任意厂商媒体 API 无需代码”的承诺；协议相同、端点可配置的
  厂商可以直接配置，特殊媒体 API 需要编译期 Adapter。
- 开发期不保留旧 Purpose 枚举、旧 policy JSON、dual-read/dual-write 或
  兼容 shim。配置模型直接切换到新控制面。

## 5. 反目标

出现以下任一情况即视为设计失败：

- 新项目为了调用模型又写一个 HTTP client、Prompt 表或 key 管理入口；
- 业务代码引用 `gpt-*`、`claude-*`、`qwen-*` 等上游模型名；
- fallback 把支持 tools 的请求降级到不支持 tools 的模型；
- 一个供应商的所有调用强制共用一个 key；
- 429 时无限重试、无退避或以随机方式绕过 Route；
- 日志、错误包、调用记录或 Admin UI 泄露密钥；
- 新增用途需要修改 `forge-model` 的封闭业务枚举；
- 模型实现通过宿主 `if module_id == ...` 分支装配；
- Agent、Assistant、业务 Module 各自维护第二套模型策略。

## 6. 备选方案

### A. 继续扩展当前 `forge-model`

保留单一 OpenAI Chat 协议和 `Purpose` 枚举，只增加更多 if/else。

优点是改动少；缺点是用途仍被拘在底座里，多媒体协议、凭证池、提示词和
Admin 所有权会继续堆在 host wiring，最终形成不可维护的 God Gateway。

**未采用。**

### B. 以外置 LiteLLM/Portkey 作为唯一模型入口

由外部代理处理多协议、key、限流和 fallback，Forge 只做薄客户端。

优点是成熟；缺点是 Forge 无法成为统一权限、审计、RouteKey、提示词、
租户预算和调用账本的权威。部署还会变成“Forge 自己一个入口，代理又一个
入口”的双入口，不满足本项目的要求。

外部网关仍可作为某个 Provider Connection 的上游，但不是 Forge 的内部
契约。

**未采用作为主方案。**

### C. Forge 内建标准网关 + 编译期 Adapter

Forge 拥有统一契约、Route、Prompt、凭证池、限流与账本；协议实现通过
稳定 Adapter SPI 组合。普通 OpenAI-compatible 厂商只配置，特殊协议增加
编译期 Adapter。

该方案保留 Forge 的确定性、授权和审计边界，也允许未来供应商扩展。

**采用。**

## 7. 领域词汇

这些词汇属于 AI Module 的业务配置，不改变 Forge 的五个顶层组合名词。

| 词 | 含义 |
|---|---|
| **Provider Connection** | 一个供应商端点/账号边界：厂商、base URL、认证方式、默认 header、TLS/代理配置 |
| **Credential** | Provider Connection 下的一组密钥；可以多组并存，独立健康、冷却、限额和优先级 |
| **Model Deployment** | 一个可调用模型部署：本地 alias、上游 model id、Operation、协议 Adapter、端点、能力、价格、限额与默认参数 |
| **Operation** | 规范化操作类型，如 chat、embedding、rerank、image-generation |
| **Route** | 稳定业务入口；包含 Operation、候选 Model Deployment 顺序、提示词绑定、参数/预算/限流策略 |
| **RouteKey** | Route 的稳定标识，例如 `support.reply`、`knowledge.embed` |
| **Prompt Template** | 可版本化的消息模板与变量/输出 Schema；按 Route 或 Locale 绑定 |
| **Invocation** | 一次逻辑调用；包含多个 Attempt，对应一次 Route 解析与 fallback 过程 |
| **Attempt** | Invocation 中对一个 Model Deployment/Credential 的一次实际请求 |
| **Admission Controller** | 调用前的预算、配额、速率、并发与冷却检查链 |
| **Protocol Adapter** | 把规范化请求映射为某协议 HTTP 请求并解析结果的编译期实现 |

## 8. 总体架构

```text
Business Module / Assistant / Run
        │
        │ forge-module-ai-api
        ▼
  AiGateway
    ├─ invoke(CallContext, ModelInvocation) -> InvocationOutcome
    ├─ stream(CallContext, ModelInvocation) -> ModelStream
    ├─ open_realtime(CallContext, RealtimeInvocation) -> RealtimeSession
    └─ poll_media(CallContext, MediaJobHandle) -> MediaJobState
        │
        ▼
  forge-model
    ├─ Route resolver
    ├─ Prompt resolver
    ├─ Eligibility filter
    ├─ Budget / admission
    ├─ Credential pool
    ├─ Retry / fallback / circuit breaker
    ├─ Usage + invocation ledger
    └─ Adapter registry
              │
              ├─ OpenAI Chat Completions adapter
              ├─ OpenAI Responses adapter
              ├─ Anthropic Messages adapter
              └─ compiled vendor/operation adapters
                        │
                        ▼
              Provider Connection + Credential
```

### 8.1 包与 Module 边界

| 区域 | 职责 |
|---|---|
| `crates/modules/forge-module-ai-api` | 跨模块稳定 DTO、`RouteKey`、`AiGateway` trait、错误码、Operation 请求/结果 |
| `crates/runtime/forge-model` | 路由解析、提示词解析、准入控制、凭证选择、fallback、预算、调用账本模型 |
| `crates/adapters/forge-model-providers` | HTTP、SSE、WebSocket 和厂商媒体 API 的协议适配 |
| `crates/modules/forge-module-ai` | Module lifecycle、Admin 资源、Admin HTTP、配置存储、菜单/权限/迁移 Contribution |
| `apps/forge-admin/server` | 只构造 typed services 并挂载 Module Contribution |
| `apps/forge-admin/web/src/admin/modules/ai` | AI 运维 UI |
| `crates/runtime/forge-secret` | 平台级异步 `SecretStore`、`SecretRef` 与 slot；复用 `forge-config::SecretString` / `SecretProvider` |
| `forge.module.integrations` | 作为 `platform.secrets` 的一个 vault 实现；不再拥有 AI 菜单、模型策略或模型 key 语义 |

依赖方向固定为
`forge-model-providers -> forge-model -> forge-module-ai-api`。SPI 与
`AdapterRegistry` 属于 `forge-model`，具体 Adapter 属于
`forge-model-providers`，禁止反向依赖形成循环。

### 8.2 一个入口

稳定入口只有：

```rust
pub trait AiGateway: Send + Sync {
    fn invoke<'a>(
        &'a self,
        ctx: CallContext,
        invocation: ModelInvocation,
    ) -> AiFuture<'a>;

    fn stream<'a>(
        &'a self,
        ctx: CallContext,
        invocation: ModelInvocation,
    ) -> AiStreamFuture<'a>;

    fn open_realtime<'a>(
        &'a self,
        ctx: CallContext,
        invocation: RealtimeInvocation,
    ) -> RealtimeFuture<'a>;

    fn poll_media<'a>(
        &'a self,
        ctx: CallContext,
        handle: MediaJobHandle,
    ) -> MediaJobFuture<'a>;
}
```

`RouteKey` 是语义入口，必须与请求类型分离：

```rust
pub struct ModelInvocation {
    pub route: RouteKey,
    pub request: ModelRequest,
}

pub struct RealtimeInvocation {
    pub route: RouteKey,
    pub request: RealtimeRequest,
}
```

`CallContext` 只承载横切信息，不承载 RouteKey。`ModelRequest` 是强类型
enum，不允许调用者直接传任意 provider JSON；Realtime 的会话生命周期不
适合伪装成普通 request/response，因此由独立 `open_realtime` 入口打开：

```rust
pub enum ModelRequest {
    Chat(ChatRequest),
    Embedding(EmbeddingRequest),
    Rerank(RerankRequest),
    Translation(TranslationRequest),
    Image(ImageRequest),
    SpeechToText(SpeechToTextRequest),
    TextToSpeech(TextToSpeechRequest),
    Video(VideoRequest),
}
```

`invoke` 返回 `InvocationOutcome`，允许同步完成或返回异步媒体任务句柄：

```rust
pub enum InvocationOutcome {
    Completed(ModelResponse),
    Accepted(MediaJobHandle),
}
```

`MediaJobHandle` 是绑定 tenant/invocation 的不透明句柄；调用者通过
`poll_media` 继续同一 Route 的任务。`open_realtime` 返回双向
`RealtimeSession`。这两个方法仍是同一 `AiGateway` 生命周期的专用入口，
不是绕过网关的第二实现。

```rust
pub struct RealtimeRequest {
    pub input_modalities: Vec<InputModality>,
    pub output_modalities: Vec<OutputModality>,
    pub instructions: Option<PromptRef>,
    pub voice: Option<String>,
    pub vad: Option<Value>,
    pub turn_detection: Option<Value>,
    pub output_format: Option<MediaFormat>,
    pub tools: Vec<ToolSpec>,
}
```

Realtime 使用 `RealtimeInvocation { route, request }`，RouteKey 不放在
`CallContext` 或内部 Adapter 调用中。

Streaming 只通过 `stream()` 表达，`ModelRequest` 不再携带另一个
`streaming: bool` 开关。V1 `stream()` 支持 Chat；Adapter 必须输出统一的
文本增量、tool delta、error 和 terminal usage 事件。流在 terminal 事件或
取消时结算 Invocation/Attempt；调用方提前 drop stream 必须取消上游请求并
记录 `AI_CANCELLED`。

便利方法只能薄封装 `invoke`，不能建立第二套执行路径。

外部 `/admin/ai/invoke` 只用于管理端验证，不是公共代理；默认关闭并受
`ai.test` 权限保护。

### 8.3 Route 不写进核心枚举

`Purpose` 不再是开放式业务配置。V1 不保留 `Purpose` 作为新调用入口。

```rust
pub struct RouteKey(String);

// 示例：
"assistant.operator.chat"
"support.reply"
"knowledge.embed"
"knowledge.rerank"
"translation.article.zh_en"
"marketing.image.cover"
"orders.risk_summary"
```

RouteKey 规则：

- 小写 ASCII，点分命名，每段只允许 `[a-z][a-z0-9_]*`；
- 第一段是 owner namespace；
- 同一作用域内唯一；
- 发布后不可原地改名，只能新建并用路由重定向策略迁移；
- 调用方只依赖字符串常量或 typed helper，不读取 Route 表来选择逻辑分支。

Route 是运行时配置，因此新增项目场景不需要改 `forge-model` 核心代码。

### 8.4 控制面快照

Connections、Credentials、Deployments、Routes、Prompts、RateLimitPolicy 和
BudgetPolicy 不能由每次请求分别读取多张表后再拼装。Admin 发布变更后生成
一个不可变快照：

```rust
pub struct ControlPlaneSnapshot {
    pub version: u64,
    pub connections: Arc<BTreeMap<String, ProviderConnection>>,
    pub deployments: Arc<BTreeMap<String, ModelDeployment>>,
    pub routes: Arc<RouteCatalog>,
    pub prompts: Arc<PromptCatalog>,
    pub admission_policies: Arc<AdmissionPolicyCatalog>,
    pub budget_policies: Arc<BudgetPolicyCatalog>,
}
```

Gateway 通过 `HotSwap<Arc<ControlPlaneSnapshot>>` 获取一次快照，Invocation
从开始到结束固定使用该版本。配置写入使用 optimistic version；快照构建、
引用完整性和 capability 预检全部通过后才替换 live snapshot。禁止读取
“新 Route + 旧 Credential”这类跨版本混合状态。

### 8.5 业务事务边界

`CallContext` 和 AI API 不携带业务 `Executor`、UnitOfWork、事务句柄或连接。
调用方必须先完成并提交业务事务，再调用 Gateway；Gateway 的预算预留、调用
账本和 usage 结算使用自己的独立事务。禁止在持有业务行锁时发起供应商网络
请求。需要异步后续动作时使用 committed event/outbox，不在模型调用期间双写
业务状态。

## 9. 可扩展性决策

### 9.1 供应商扩展

支持两层扩展：

1. **配置扩展**

   OpenAI-compatible、OpenAI Responses 或 Anthropic Messages 风格的厂商通过
   Provider Preset 配置：

   - base URL；
   - 认证 header；
   - Operation 对应 endpoint path；
   - endpoint method；
   - 默认 query/header；
   - 参数名映射；
   - capability 默认值。

2. **编译期 Adapter 扩展**

   协议或媒体流程明显不同（例如厂商原生异步视频任务）时，新增 Rust
   Adapter，实现稳定 trait 并注册到 `AdapterRegistry`。Adapter 随产品二进制
   编译，经过 conformance；不支持动态加载、脚本或运行时插件。

首批预置目标：

- OpenAI：Chat Completions、Responses；
- Azure OpenAI：Responses/Chat；
- Anthropic：Messages；
- DeepSeek：Chat Completions；
- Moonshot/Kimi：Chat Completions；
- 阿里百炼/Qwen：兼容 Chat/Embedding，Rerank 与媒体端点通过 Config/Preset；
- 火山方舟：兼容 Chat/Embedding，图像/视频通过编译期 Operation Adapter；
- SiliconFlow 等兼容厂商：Custom OpenAI-compatible；
- Google Gemini：原生协议可作为下一编译期 Adapter，不在 V1 冒充已支持。

Preset 只提供可编辑默认值；实际能力以每个 Model Deployment 的配置和
conformance 结果为准。

```rust
pub struct ProviderPreset {
    pub id: String,
    pub version: u32,
    pub display_name: String,
    pub auth: AuthScheme,
    pub default_headers: BTreeMap<String, String>,
    pub operation_defaults: BTreeMap<OperationKind, PresetEndpoint>,
    pub parameter_schema: ParameterSchema,
    pub parameter_aliases: BTreeMap<String, String>,
    pub capability_defaults: BTreeMap<OperationKind, OperationCapabilities>,
    pub rate_limit_defaults: BTreeMap<OperationKind, RateLimitPolicy>,
    pub rate_limit_headers: RateLimitHeaderMap,
    pub provider_error_codes: BTreeMap<String, String>,
}
```

Preset 是运行时只读目录，由编译期注册；Admin 只可基于 Preset 创建可编辑
Connection/Deployment。Preset 版本必须写入 conformance 与调用快照，未知
Preset 或版本不匹配时 fail closed。

### 9.2 Operation 扩展

V1 固定标准 OperationKind，保证统一契约和类型安全：

```rust
pub enum OperationKind {
    Chat,
    Embedding,
    Rerank,
    Translation,
    ImageGeneration,
    ImageEdit,
    SpeechToText,
    TextToSpeech,
    Realtime,
    VideoGeneration,
}
```

未来新增 Operation 必须增加规范 DTO、Adapter、测试、Admin UI 和迁移，
而不是塞入任意 JSON。业务“用途”通过 Route 扩展，不需要新增 Operation。

## 10. 协议与 Operation 支持矩阵

| Operation | OpenAI Chat | OpenAI Responses | Anthropic Messages | 兼容厂商 | 媒体 Adapter |
|---|---:|---:|---:|---:|---:|
| Chat / tools / structured output | 是 | 是 | 是 | 是 | - |
| Embedding | OpenAI embeddings endpoint | - | - | 多数支持 | 可按厂商 |
| Rerank | - | - | - | 视厂商 | 是 |
| Translation | Chat 映射 | Responses 映射 | Messages 映射 | 是 | 专用端点可选 |
| Image generate/edit | - | - | - | 视厂商 | 是 |
| Speech-to-text / TTS | - | - | - | 视厂商 | 是 |
| Realtime | - | - | - | 视厂商 | 是 |
| Video generation | - | - | - | 视厂商 | 是；需异步任务规范 |

一个 Model Deployment 只对应一个 Operation 和一个 EndpointBinding。同一
Connection 可以同时拥有 Chat Deployment 与 Video Deployment，例如 Chat
使用 OpenAI-compatible，而视频使用原生异步 API。
OpenAI Responses 是 chat 协议，不是 embedding/media 的通用协议；这些
Operation 使用独立 endpoint adapter，只是可以共享同一个 Connection 与
Credential。

### 10.1 V1 落地状态

UI 与文档必须按以下状态标注，不能因为 Preset 存在就显示为“可用”：

| 能力 | V1 状态 | 规则 |
|---|---|---|
| Chat Completions / Responses / Messages | Ready | fixture + 至少一次 live conformance 后启用 |
| Embedding / Rerank | Ready | OpenAI-compatible fixture；厂商 Preset 需 conformance |
| Translation | Ready | Chat bridge 或专用 endpoint 均可，必须过 segment/glossary 测试 |
| Image / STT / TTS | Conformance required | 有统一 Operation 与 fixture；厂商条目未过 conformance 前只显示草稿 |
| Realtime / Video | Contract first | 可接入编译期 Adapter；未过 live conformance 前不得标 Ready |
| Custom OpenAI-compatible Preset | Config only | 仅创建草稿，模型能力由管理员确认并测试 |

状态 `Ready` 必须来自当前 Deployment 的成功 conformance 记录，不能只来自
Preset 默认值。

## 11. 核心契约

### 11.1 CallContext

```rust
pub struct CallContext {
    pub request_id: String,
    pub trace_id: String,
    pub tenant_id: Option<String>,
    pub actor_id: Option<String>,
    pub run_id: Option<String>,
    pub deadline: Option<SystemTime>,
    pub idempotency_key: Option<String>,
    pub data_policy: DataPolicy,
}
```

`request_id` 和 `trace_id` 必填。tenant/actor/run 用于预算、隔离、审计与
租户 Route 覆盖。RouteKey 只存在于 `ModelInvocation`，避免两处 route
语义。

### 11.2 规范化请求

所有请求共享：

- RouteKey；
- PromptRef（可选，由 Route 绑定补全）；
- 输入内容或媒体引用；
- 输出 Schema；
- deadline；
- common params；
- provider options；
- idempotency key。

Chat 使用规范化消息项：

```rust
pub enum ContentPart {
    Text { text: String },
    Image { source: MediaRef },
    Audio { source: MediaRef },
    Video { source: MediaRef },
    Document { source: MediaRef },
}

pub enum ChatItem {
    Message { role: MessageRole, content: Vec<ContentPart> },
    ToolCall { call_id: String, name: String, arguments: Value },
    ToolResult { call_id: String, output: Value },
}
```

媒体统一使用 `MediaRef { uri, mime_type, sha256, expires_at }`，不把大块
binary 放入调用账本。

### 11.3 规范化结果

```rust
pub struct ModelResponse {
    pub invocation_id: String,
    pub route: RouteKey,
    pub operation: OperationKind,
    pub output: ModelOutput,
    pub resolved: ResolvedInvocation,
    pub usage: Usage,
    pub attempts: Vec<AttemptSummary>,
    pub finish_reason: Option<String>,
}

pub struct ResolvedInvocation {
    pub deployment_id: String,
    pub provider_connection_id: String,
    pub credential_id: Option<String>,
    pub upstream_model: String,
    pub protocol: AdapterId,
    pub prompt_key: Option<String>,
    pub prompt_version: Option<String>,
    pub prompt_hash: Option<String>,
    pub route_version: u64,
    pub control_plane_version: u64,
}
```

`credential_id` 可记录，secret 永不进入结果。

Adapter 必须把供应商速率反馈归一化，不能把原始 header 散落到各调用点：

```rust
pub struct ProviderFeedback {
    pub retry_after: Option<Duration>,
    pub remaining_requests: Option<u64>,
    pub remaining_tokens: Option<u64>,
    pub request_reset_at: Option<SystemTime>,
    pub token_reset_at: Option<SystemTime>,
}
```

### 11.4 Translation 语义

Translation 是独立 Operation，不允许只用“在 chat 里顺便说一句请翻译”的
隐式语义：

```rust
pub struct TranslationRequest {
    pub source_language: Option<LanguageTag>, // None = auto
    pub target_language: LanguageTag,
    pub segments: Vec<TranslationSegment>,
    pub glossary: Vec<GlossaryEntry>,
    pub preserve_formatting: bool,
    pub prompt: Option<PromptRef>,
}

pub struct TranslationOutput {
    pub segments: Vec<TranslatedSegment>,
    pub detected_source_language: Option<LanguageTag>,
    pub warnings: Vec<String>,
}
```

Adapter 可以用 Chat/Responses/Messages 实现，也可以调用专用翻译端点，但
必须返回相同 segment id、顺序与格式约束。术语表冲突必须产生显式 warning
或失败，不得静默忽略。

### 11.5 稳定错误码

```text
AI_INVALID_REQUEST
AI_ROUTE_NOT_FOUND
AI_ROUTE_KIND_MISMATCH
AI_NO_ELIGIBLE_DEPLOYMENT
AI_CAPABILITY_UNSATISFIED
AI_PROMPT_NOT_FOUND
AI_PROMPT_VARIABLE_MISSING
AI_PROMPT_VALIDATION_FAILED
AI_SCHEMA_VALIDATION_FAILED
AI_CREDENTIAL_MISSING
AI_ALL_CREDENTIALS_COOLING
AI_RATE_LIMITED
AI_QUOTA_EXHAUSTED
AI_BUDGET_EXCEEDED
AI_UNPRICED_OPERATION
AI_DEADLINE_EXCEEDED
AI_PROVIDER_AUTH
AI_PROVIDER_POLICY_DENIED
AI_PROVIDER_CONTENT_FILTER
AI_CONTEXT_TOO_LONG
AI_PROVIDER_UNAVAILABLE
AI_INVALID_PROVIDER_RESPONSE
AI_OUTCOME_UNKNOWN
AI_CANCELLED
AI_UNSUPPORTED_OPERATION
AI_CONFORMANCE_FAILED
```

对外错误只包含稳定 code、脱敏消息、可选 `Retry-After` 与 invocation id。

## 12. 调用解析流程

```text
1. 校验 CallContext + ModelInvocation
2. 解析租户/全局 Route，并验证 Operation 一致
3. 解析 Prompt 版本或调用侧显式 Prompt
4. 合并参数：connection < model default < route < request
5. 计算输入模态、上下文、tools、schema 等 Requirements
6. 过滤不满足能力的 Deployment
7. 预留 tenant/route 硬预算并获取 Connection 级 admission
8. 选择可用 Credential
9. 获取 Deployment/Credential 级 admission
10. 调用 Adapter
11. 成功：规范化结果、记录 Usage，返回 Completed 或持久化的 Accepted
    MediaJobHandle
12. 可重试失败：冷却/降级、切 key 或下一候选
13. 失败：记录 Attempt 链并返回稳定错误
```

解析必须生成本次 Invocation 的不可变 Route/Prompt/参数快照。Admin 在调用
进行时修改配置，不得改变已开始调用所使用的策略。

## 13. 路由、能力与 fallback

### 13.1 Route 配置

```rust
pub struct RouteDefinition {
    pub key: RouteKey,
    pub owner: String,
    pub operation: OperationKind,
    pub targets: Vec<RouteTarget>,
    pub prompt_binding: Option<PromptBinding>,
    pub requirements: RouteRequirements,
    pub params: ParameterOverrides,
    pub admission: AdmissionPolicyRef,
    pub data_policy: DataPolicy,
    pub version: u64,
}

pub struct RouteTarget {
    pub deployment_id: String,
    pub enabled: bool,
    pub param_overrides: ParameterOverrides,
}
```

`targets` 是有序主备链，不允许网关自行追加未配置对象；随机/canary 路由留作
未来显式策略。

### 13.2 Eligibility

以下条件在发出任何供应商请求前验证：

- Operation 支持；
- 输入/输出 modality；
- tools、strict JSON Schema；
- streaming 能力只在 `AiGateway::stream` 路径检查，`invoke` 不要求该能力；
- context window、max output tokens；
- embedding dimensions；
- rerank document 上限；
- media size/duration/format；
- provider data policy；
- conformance 状态；
- deployment/credential 启用与冷却；
- 租户或 Route 的显式要求。

失败必须返回 `AI_NO_ELIGIBLE_DEPLOYMENT` 或
`AI_CAPABILITY_UNSATISFIED`，并指出缺失能力，不得尝试“可能能用”的模型。

### 13.3 Fallback

- 只在同一 Route 的候选链中发生；
- 候选必须满足同一 Operation 和全部 Requirements；
- `401/403/quota` 先尝试同一 Deployment 的其他可用 Credential；
- `429` 遵循 `Retry-After`，冷却该 Credential，再尝试同 Deployment 其他
  Credential；
- `5xx`/timeout 使用有上限的指数退避和 jitter；
- `400/422` 请求错误不重试；
- 结果 Schema 校验失败可尝试下一候选，但必须记录为失败 Attempt；
- 发生网络错误且无法确认供应商是否已接受请求时记录
  `outcome_unknown=true`；只有 Adapter 声明可安全重试或存在 idempotency
  guarantee 时才自动重放；
- 每次 Invocation 的 retry/fallback 次数有硬上限。

## 14. Provider Connection、Model 与多凭证

### 14.1 Provider Connection

```rust
pub struct ProviderConnection {
    pub id: String,
    pub preset_id: Option<String>,
    pub display_name: String,
    pub base_url: String,
    pub auth: AuthScheme,
    pub default_headers: BTreeMap<String, String>,
    pub enabled: bool,
    pub data_policy: ProviderDataPolicy,
    pub status: ConnectionStatus,
}
```

Base URL 必须经过现有 SSRF/egress 策略校验。默认禁止 redirect 到未验证主机。

### 14.2 Model Deployment

```rust
pub struct ModelDeployment {
    pub id: String,
    pub alias: String,
    pub connection_id: String,
    pub upstream_model: String,
    pub operation: OperationKind,
    pub enabled: bool,
    pub endpoint: EndpointBinding,
    pub capabilities: OperationCapabilities,
    pub billing: BillingScheme,
    pub limits: ModelLimits,
    pub default_params: ParameterOverrides,
    pub conformance: ConformanceState,
}

pub struct EndpointBinding {
    pub adapter_id: AdapterId,
    pub endpoint_path: String,
    pub method: HttpMethod,
    pub stream_path: Option<String>,
}
```

`alias` 是 Forge 内稳定名称；`upstream_model` 才是厂商模型字符串。Route
引用 deployment id，不直接引用上游模型。一个 Deployment 只表达一个
Operation，能力、参数、计费、限流和端点均属于该 Operation。同一
Connection 需要 Chat 与 Embedding 时创建两条 Deployment，禁止在一个对象
里维护 Operation map。

计费使用强类型方案，不允许一个通用 price JSON 在运行期猜单位：

```rust
pub enum BillingScheme {
    Tokens {
        input_per_million: Decimal,
        output_per_million: Decimal,
        cached_input_per_million: Option<Decimal>,
    },
    PerImage { price_per_image: Decimal },
    PerSecond { price_per_second: Decimal },
    PerCharacter { price_per_character: Decimal },
    Hybrid(Vec<BillingComponent>),
}
```

每个 BillingScheme 必须声明估算和结算所需的 Usage 字段；缺失计价单位时
返回 `AI_UNPRICED_OPERATION`，不得静默按 0 成本继续。

### 14.3 Credentials

一个 Provider Connection 可有多条 Credential：

```rust
pub struct ProviderCredential {
    pub id: String,
    pub connection_id: String,
    pub label: String,
    pub secret_ref: String,
    pub priority: i32,
    pub weight: u32,
    pub enabled: bool,
    pub limits: CredentialLimits,
    pub cooldown_until: Option<SystemTime>,
    pub last_error_code: Option<String>,
}
```

选择规则：

1. 过滤 disabled、冷却或超限的 key；
2. priority 高者优先；
3. 同 priority 使用稳定加权 round-robin；
4. realtime 等有会话状态的调用可 sticky 到相同 credential；
5. 选择原因写入 Attempt；
6. Admin 只显示 presence、label、状态与最后错误，不返回 secret。

Credential 只保存 `SecretRef`，不保存 secret 明文：

```rust
pub enum SecretRef {
    Vault(String), // vault:ai/credential/<id>
    Env(String),   // env:OPENAI_API_KEY
}
```

`forge-secret` 提供平台级 `SecretStore` / `SecretStoreSlot`，Integrations
vault 只是其中一个实现。AI Module 依赖 `platform.secrets` Seam，而不是
依赖完整 `forge.module.integrations`。`Env` 只用于 Profile 引导、CI 和
明确选择的部署期 secret source；Admin
写入的新 secret 必须进入 vault。任何 resolver 不可用时 AI Module fail
closed，不回退到日志或数据库明文。

Secret 写入与 Credential 元数据写入必须是可恢复流程：先验证并写入
vault，再提交元数据；失败时保留旧元数据并写入审计错误，不产生“元数据
指向不存在 secret”的静默状态。

## 15. 参数模型

参数分三层：

1. **CommonParams**：temperature、top_p、seed、max_output_tokens、stop、
   reasoning、response_schema 等规范字段；streaming 不属于参数，由
   `AiGateway::stream` 路径表达；
2. **OperationParams**：rerank `top_n`、TTS `voice`、image `size`、
   video `duration`、realtime `vad` 等强类型字段；
3. **ProviderOptions**：厂商扩展键，使用 namespaced map，例如
   `qwen.enable_thinking`、`anthropic.thinking_budget`。

合并优先级：

```text
Protocol defaults
  < Provider Connection defaults
  < Model defaults
  < Route overrides
  < Request overrides
```

安全规则：

- `model`、`messages`、`input`、`prompt`、认证 header 等保留字段不可被
  ProviderOptions 覆盖；
- 每个 Adapter 声明允许的扩展键与 JSON 类型；
- 未知扩展键在保存配置时失败，或在请求时返回稳定错误；
- 所有参数在发请求前固化为 invocation snapshot；
- 不允许因为某厂商拒绝参数而静默删除业务要求的字段。

## 16. 限流、预算与侧栏扩展

### 16.1 内置 Admission 链

```rust
pub struct RateLimitPolicy {
    pub scope: RateLimitScope, // Connection | Credential | Deployment
    pub requests_per_minute: Option<u32>,
    pub tokens_per_minute: Option<u32>,
    pub max_concurrency: Option<u32>,
}

pub struct RateLimitHeaderMap {
    pub retry_after: Vec<String>,
    pub remaining_requests: Vec<String>,
    pub remaining_tokens: Vec<String>,
    pub request_reset: Vec<String>,
    pub token_reset: Vec<String>,
}
```

```text
Resolve Route / select Deployment
  → reserve tenant/route hard budget
  → acquire Connection-level admission
  → select Credential candidate
  → acquire Deployment + Credential admission
  → Provider cooldown / Retry-After
  → Adapter call
```

内置策略分为“硬账本”和“快速限流”两类：

- 每 tenant/route 的 token、成本、日配额是硬账本，必须使用共享
  `BudgetLedger`；
- 每 deployment 的并发和每 credential 的 RPM/TPM/并发属于快速限流，
  单进程实现可以原子管理，但多实例部署必须使用分布式实现；
- 429/`Retry-After` 动态冷却 credential；
- Adapter 将 `remaining/reset` 响应头规范化为 `ProviderFeedback`，再由
  admission 更新窗口；
- 预算在请求前通过共享账本预留，完成后按真实 usage 结算；
- 硬预算超限 fail closed，不调用供应商；
- 单进程 `InMemoryAdmissionController` 不得承担“全局硬预算”职责。

主动与被动限流必须闭环：

- 主动侧在调用前获取请求数、token 估算与并发 lease；
- 被动侧从 429、`Retry-After`、`x-ratelimit-*`、
  `anthropic-ratelimit-*` 等响应头校准剩余额度；
- Connection 级总帽在选 key 前获取，Credential 级 lease 必须在选中 key
  后获取；
- lease 获取失败可以排队、换 key 或换 fallback，但必须记录
  `admission_decision` 与 `rate_delayed_ms`。

### 16.2 多实例语义

核心 trait：

```rust
#[async_trait]
pub trait AdmissionController: Send + Sync {
    async fn admit(&self, ctx: &AdmissionContext) -> Result<AdmissionLease, AiError>;
    async fn settle(
        &self,
        lease: AdmissionLease,
        usage: &Usage,
        feedback: &ProviderFeedback,
    ) -> Result<(), AiError>;
}

#[async_trait]
pub trait BudgetLedger: Send + Sync {
    async fn reserve(&self, req: &BudgetRequest) -> Result<BudgetLease, AiError>;
    async fn settle(&self, lease: BudgetLease, usage: &Usage) -> Result<(), AiError>;
    async fn release(&self, lease: BudgetLease) -> Result<(), AiError>;
}
```

V1 提供 `PgBudgetLedger` 作为成本/配额权威，并提供
`InMemoryAdmissionController` 作为单进程快速限流。若部署是多 HTTP/worker
实例，必须配置分布式 `AdmissionController` 才能声明全局 RPM/TPM；没有
分布式实现时 UI 和文档必须明确“本实例速率限额”，但共享硬预算仍必须由
Postgres 账本保证。

### 16.3 后续限流侧栏

不实现任意脚本侧栏，但保留组合入口：

- 多个 `AdmissionController` 按固定顺序组成 pipeline；
- 业务项目可以提供编译期 policy adapter；
- 自定义策略只能 Allow/Defer/Reject，不能修改 Invocation 的 Route 快照；
- 拒绝必须带稳定 code；
- 预算、配额与并发检查顺序可配置，但安全底线不可被移除。
- 未实现的 sidecar/distributed backend 不暴露配置项，也不允许静默回退；
  新增 backend 时必须同时提供实现、健康检查和测试。

## 17. 提示词中心

### 17.1 Prompt Model

```rust
pub struct PromptDefinition {
    pub key: String,
    pub owner: String,
    pub locale: Option<String>,
    pub variables: Vec<PromptVariable>,
    pub output_schema: Option<SchemaRef>,
    pub active_version: Option<String>,
}

pub struct PromptVersion {
    pub prompt_key: String,
    pub version: String,
    pub status: PromptStatus, // draft | published | archived
    pub messages: Vec<PromptMessageTemplate>,
    pub fragments: Vec<PromptFragmentRef>,
    pub content_hash: String,
    pub created_by: String,
    pub published_at: Option<SystemTime>,
}
```

### 17.2 渲染

- 只支持受限变量占位符 `{{ variable }}`、fragment include 和静态文本；
- 不执行表达式、脚本、SQL 或网络请求；
- 变量必须声明类型、required/default；
- 缺失/多余变量在供应商调用前失败；
- 输出 Schema 作为 prompt version 的一部分；
- 渲染后的 prompt 默认只记录 hash 与字节数；原文记录必须显式开启、脱敏并
  设置 TTL。

### 17.3 版本与绑定

- 草稿可编辑；
- 发布后不可修改，只可归档或复制新版本；
- Route 可绑定固定版本或“当前 published”；
- 调用账本记录实际解析到的 prompt key/version/hash；
- locale 解析顺序：Route 精确 locale → 语言级 fallback → 默认版本；
- Prompt publish 需要单独权限与审计事件。

## 18. 数据模型

Migration 由 `forge-module-ai` 的 `MigrationContribution` 登记。

| 表 | 职责 |
|---|---|
| `forge_ai_provider_connection` | 供应商连接、base URL、认证、默认 header、状态 |
| `forge_ai_provider_credential` | 多 key 元数据、优先级、限额、冷却状态、`SecretRef` |
| `forge_ai_model_deployment` | 单 Operation、本地 alias、上游模型、Adapter/endpoint、能力、BillingScheme、参数与状态 |
| `forge_ai_route` | RouteKey、owner、Operation、requirements、版本、作用域 |
| `forge_ai_route_target` | 有序候选链与 per-target overrides |
| `forge_ai_prompt` | Prompt key、owner、locale、变量定义 |
| `forge_ai_prompt_version` | 不可变版本、消息、Schema、hash、发布状态 |
| `forge_ai_prompt_binding` | Route/locale 到 Prompt version 的绑定 |
| `forge_ai_media_job` | 异步媒体任务句柄、Adapter 外部 job id、状态与恢复信息 |
| `forge_ai_invocation` | 逻辑调用的 control-plane version、route、prompt、模型、usage、成本、状态 |
| `forge_ai_attempt` | 每次实际请求的 credential、admission、错误、延迟、fallback reason |
| `forge_ai_rate_limit_policy` | Connection/Credential/Deployment 的主动限流覆盖与版本 |
| `forge_ai_budget_policy` | tenant/route 的成本、token、日配额策略与告警阈值 |
| `forge_ai_budget_window` | tenant/route 的共享预算预留、结算与过期回收 |
| `forge_ai_conformance_run` | Deployment/Adapter 的协议与能力验证结果 |
| `forge_ai_usage_daily` | 可选幂等汇总，供 UI 查询 |

结构化身份字段使用列；Capability、参数、价格等可演进结构使用带
`schema_version` 的 JSONB，并经过 Rust 类型校验。所有配置写操作带
optimistic version 与审计。

新控制面不读取 `forge_ai_policy` 单行 JSON，也不做旧 Purpose 映射。
开发数据库通过新的 bootstrap/seed 生成 Connection、Deployment、Route 和
Prompt；切换时直接删除旧表、旧 loader 与 host wiring。需要本地实验数据时
使用开发 seed 或一次性外部脚本，不把迁移/兼容逻辑编译进产品路径。

## 19. Admin HTTP

Admin Module 提供受保护路由：

```text
GET    /admin/ai/overview
GET    /admin/ai/connections
POST   /admin/ai/connections
PUT    /admin/ai/connections/{id}
POST   /admin/ai/connections/{id}/test
GET    /admin/ai/connections/{id}/credentials
POST   /admin/ai/connections/{id}/credentials
PUT    /admin/ai/connections/{id}/credentials/{credential_id}
DELETE /admin/ai/connections/{id}/credentials/{credential_id}
GET    /admin/ai/models
POST   /admin/ai/models
PUT    /admin/ai/models/{id}
POST   /admin/ai/models/{id}/discover
POST   /admin/ai/models/{id}/conformance
GET    /admin/ai/routes
POST   /admin/ai/routes
PUT    /admin/ai/routes/{key}
POST   /admin/ai/routes/{key}/resolve
GET    /admin/ai/rate-limit-policies
POST   /admin/ai/rate-limit-policies
PUT    /admin/ai/rate-limit-policies/{id}
DELETE /admin/ai/rate-limit-policies/{id}
GET    /admin/ai/budget-policies
POST   /admin/ai/budget-policies
PUT    /admin/ai/budget-policies/{id}
DELETE /admin/ai/budget-policies/{id}
GET    /admin/ai/prompts
POST   /admin/ai/prompts
GET    /admin/ai/prompts/{key}/versions
POST   /admin/ai/prompts/{key}/versions
POST   /admin/ai/prompts/{key}/versions/{version}/publish
POST   /admin/ai/prompts/{key}/preview
GET    /admin/ai/invocations
GET    /admin/ai/invocations/{id}
GET    /admin/ai/usage
```

所有这些路由通过 Contributions 写出，不保留 host 直接 `.route(...)` 的
AI 旁路。

AdminResource 与自定义面职责：

| Resource id | Actions | Scope | 约束 |
|---|---|---|---|
| `ai_connection` | create/read/update/delete/test | `ai_connection.scope.all` | 不包含 secret 字段；测试是显式 Command |
| `ai_model` | create/read/update/delete/test/discover/conformance | `ai_model.scope.all` | 发现模型只产生 disabled draft |
| `ai_route` | create/read/update/delete/resolve | `ai_route.scope.all` | 发布版本与候选链显式校验 |
| `ai_rate_limit_policy` | create/read/update/delete | `ai_rate_limit_policy.scope.all` | 可从 Connection/Deployment 编辑面板建立 |
| `ai_budget_policy` | create/read/update/delete | `ai_budget_policy.scope.all` | 可从 Route/Usage 编辑面板建立 |
| `ai_prompt` | create/read/update/publish/archive/preview | `ai_prompt.scope.all` | version 发布后不可修改 |
| `ai_invocation` | read/list | `ai_invocation.scope.all` | 只读；payload 默认脱敏 |
| `ai_usage` | read/list | `ai_usage.scope.all` | 只读聚合 |

Credential 不进入通用 AdminResource CRUD。它只能通过
`/admin/ai/connections/{id}/credentials` 专用接口写入，避免字段自动生成、
mass assignment 或列表序列化泄漏 secret。Connection test、Model
discover/conformance、Route resolve、Prompt preview/publish 都是显式
Command/Query，不伪装成普通 update。

权限：

```text
ai.connection.read
ai.connection.write
ai.model.read
ai.model.write
ai.model.test
ai.route.read
ai.route.write
ai.rate_limit.read
ai.rate_limit.write
ai.budget.read
ai.budget.write
ai.prompt.read
ai.prompt.write
ai.prompt.publish
ai.invocation.read
ai.usage.read
ai.test
```

所有写、测试、发布与重置动作写 AuditSink；secret 只记录“set/clear”字段名。

## 20. Admin 前端

AI 继续位于“基础设施 → 大模型”，拥有统一子导航：

```text
大模型
├─ 概览
├─ 供应商连接
├─ 模型部署
├─ 用途路由
├─ 提示词
├─ 调用记录
└─ 用量成本
```

### 20.1 供应商连接

- Preset 快速连接：OpenAI、Azure、Anthropic、DeepSeek、Kimi、百炼/Qwen、
  火山方舟、Custom OpenAI-compatible；
- 编辑 base URL、认证、header、Operation endpoint；
- Credential Pool 子表：label、presence、优先级、weight、限额、健康/冷却；
- 展示 Preset 默认限流、connection/credential 覆盖、近期 429 与 cooldown 原因；
- RateLimitPolicy 的创建/编辑使用本页 Drawer，不新增重复的限流页面；
- 添加/轮换/禁用单个 key；
- “测试连接”分别验证认证、模型列表、最小 generation，而不是仅接受任何
  HTTP 4xx。

### 20.2 模型部署

- 一条 Deployment 本地 alias、上游 model 和唯一 Operation；
- 该 Operation 的 Adapter、endpoint 与流式 endpoint；
- modality、tools、strict JSON、context、max output、embedding dims、
  rerank docs、media limits；
- 默认参数、BillingScheme、限额、数据策略、conformance 状态；
- 从供应商发现模型只生成草稿，不自动启用。

### 20.3 Route

- RouteKey、owner、Operation；
- 主/备候选排序；
- 能力要求；
- prompt binding；
- 参数覆盖；
- 预算/限流策略；
- BudgetPolicy 的创建/编辑使用本页 Drawer，不新增重复的预算页面；
- “解析预览”展示实际选择、缺失能力与失败原因，不调用模型。

### 20.4 Prompt

- 版本列表、diff、发布与归档；
- 变量声明和立即校验；
- 多 locale；
- 渲染预览；
- 使用测试变量做 dry render，管理员显式确认后才执行模型测试；
- 显示哪些 Route 绑定该 Prompt。

### 20.5 调用与用量

- 按 route/tenant/model/provider/status/时间过滤；
- 查看 Attempt 链、fallback reason、是否 outcome unknown；
- token、媒体单位、成本、延迟；
- 默认不显示 prompt 原文，只有具备权限且开启审计时才可临时查看脱敏 payload。

前端必须：

- 使用 TanStack Query；
- query key 放入全部过滤条件；
- mutation 后精确 invalidate；
- 页面不使用自定义 cache、race counter 或手写 invalidation map；
- API 通过 `src/spec` / `src/admin` 层，不绕过统一 client；
- 文案中英文键对齐。

## 21. 安全

- Provider base URL、endpoint override 和 discovered URL 均走 SSRF/egress
  校验；
- 默认拒绝 redirect 到未批准主机；
- secret 只在 vault 与内存 lease 中存在，不进入日志、错误、Span、DTO、
  调用账本；
- Prompt 与用户内容默认不写完整日志；
- 调用记录有 retention/TTL 与删除机制；
- 租户 Route/Credential 不得跨 tenant 解析；
- 数据策略不满足时 fail closed；
- ProviderOptions 不能覆盖认证、model、messages/input 等保留字段；
- Model/Prompt/Route 发布需要审计与权限；
- Agent/Assistant 通过同一 AiGateway，保持 acting principal，不使用特权 key。

## 22. 可观测性

每次 Invocation 至少记录：

- invocation id、request id、trace id；
- tenant、route、route version；
- control plane snapshot version；
- operation；
- prompt key/version/hash（若使用）；
- 最终 deployment/provider/protocol/upstream model；
- credential id（不含 secret）；
- 每个 Attempt 的状态、错误码、延迟、fallback reason；
- admission scope/decision、rate delayed ms、provider rate-limit code；
- input/output/cached/reasoning tokens；
- image/video/audio/document/embedding units；
- 成本、价格快照、provider request id；
- cancelled、outcome_unknown、conformance 状态。

指标标签只使用有界值：operation、route、provider、adapter、status。不得把
request id、prompt 内容或上游 model 字符串作为无限基数标签。
上游 model、credential id 等应作为账本列或结构化 Span 属性记录，不进入
Prometheus label。

## 23. 测试与验收

### 23.1 单元与契约

- RouteKey 校验与序列化；
- Route 解析、租户覆盖、版本快照；
- capability 过滤，tools/JSON/modality/context 不满足时不发请求；
- 参数合并与保留字段保护；
- Prompt 渲染、缺失变量、版本发布不可变；
- Credential priority、weight、冷却和 sticky；
- retry/fallback 上限、Retry-After、outcome unknown；
- budget reserve/settlement；
- admission pipeline 顺序与拒绝码。

### 23.2 Adapter fixtures

每个 Adapter 至少覆盖：

- happy path；
- streaming 与最终 usage；
- tools 与 tool result round-trip；
- JSON Schema；
- 429 + Retry-After；
- 401/403/quota；
- 5xx/timeout；
- malformed response；
- context overflow；
- 保留字段不能被扩展参数覆盖；
- 媒体 asynchronous job accepted/poll/completed；
- cancellation。

### 23.3 Admin / UI

- feature off 无菜单、路由、表、依赖、前端页面；
- 所有密钥字段只显示 configured，不出现明文；
- preset 创建、credential 轮换、连接测试；
- route resolve preview；
- prompt dry render 与 publish；
- invocation filters；
- TanStack Query key/invalidation 测试；
- i18n、权限与审计测试。

### 23.4 端到端验收

1. 同一 Route 可配置 OpenAI Chat 主候选和 Anthropic Messages fallback。
2. OpenAI Chat 主候选返回 429 时，同连接其他 credential 被尝试；全部冷却后
   才进入下一 Deployment。
3. tool_use Route 不会落到不支持 tools 的模型。
4. 新增 `support.classify` Route 无需修改 Rust 核心。
5. Prompt 发布后修改草稿不影响已发布版本；调用账本记录精确版本与 hash。
6. embedding、rerank、image、TTS/STT 通过同一 `AiGateway` 入口执行。
7. 断网导致结果未知时账本标记 `outcome_unknown`，不进行不安全重放。
8. 异步视频任务在进程重启后仍可通过 `poll_media` 恢复；Realtime 通过
   `open_realtime` 建立，不经过普通 HTTP request。
9. 两个 Gateway 实例共享同一 Postgres 预算账本时，无法同时超支同一
   tenant/route 硬预算。
10. Translation 的 segment id、顺序、术语表和格式约束可验证。
11. 模块关闭后 release build 不含 AI 路由、SQL migration、provider adapter
   与前端页面。
12. 多 key 的任一 secret 不出现在 API、日志、错误、trace 或 UI。
13. Assistant/业务调用切换为 `forge-module-ai-api` 后不存在第二模型入口。

## 24. 开发期干净切换

项目仍在开发期，不设计运行期兼容路径：

1. 新契约、Module、表、Gateway 与 Adapter 可在独立 feature 下完成；
2. Assistant/Runs/业务调用做一次原子 cutover，全部改用 RouteKey；
3. 同一 cutover 删除 `ai_policy.rs`、`http/ai_policy.rs`、
   `wiring/ai_gateway.rs`、旧 `Purpose` 枚举和旧 policy JSON loader；
4. 新 AI Module 独占菜单、权限、Admin 路由、表与迁移；
5. `integrations` 只作为 `platform.secrets` 的 vault 实现；
6. 不实现 dual-read、dual-write、旧 key alias、旧 Purpose parse 或兼容 shim；
7. 开发环境通过 seed 重建控制面数据，不把一次性数据搬迁逻辑编译进产品。

Profile 的 `[ai]` 只负责启用/裁剪与选择 bootstrap seed，不再承载
provider、model、purpose/route 和 prompt 权威配置；数据库控制面是运行时
唯一权威。

```toml
[ai]
enabled = true
bootstrap_seed = "default"
```

`AiBootstrapSeed` 是代码内只读、带 version 的强类型数据，包含
Connection（不含 secret）、Deployment、Route、Prompt、RateLimitPolicy 和
BudgetPolicy。仅控制面为空时自动应用；已有数据时不得覆盖。CI/demo 使用
同一 seed，测试断言重复执行幂等。Provider key 仍需通过 `SecretStore`
单独提供。

## 25. 风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| 厂商“兼容”程度不一致 | 高 | Adapter matrix、fixture + live conformance、Preset 不宣称未测能力 |
| 参数/能力元数据漂移 | 高 | Model 配置版本、conformance 状态、失败时拒绝候选 |
| 多实例预算/限流不精确 | 高 | 硬预算走共享 Postgres；RPM/TPM 明确 per-process 并要求分布式 Admission Adapter |
| fallback 改变答案质量 | 高 | Route 显式链、能力过滤、记录 fallback、eval gate |
| Prompt 泄露或无限留存 | 高 | hash-first、显式 payload 开关、redaction、TTL |
| 新旧路径短暂并存 | 中 | feature gate 隔离；同一 cutover 删除旧路径，禁止产品兼容层 |
| 媒体 API 长任务 | 高 | accepted/poll/completed 状态机、idempotency、outcome unknown |
| 供应商锁定 | 中 | Route + Deployment 间接层、稳定本地 alias |
| 新增 Adapter 绕过安全 | 高 | 统一 HTTP/SSE/WebSocket client、egress 策略、Adapter conformance |

## 26. 本设计的明确决定

- 采用 Forge 内建网关，不把 LiteLLM 作为唯一入口。
- 采用 `RouteKey`，不继续扩展封闭 `Purpose`。
- Provider 支持配置扩展与编译期 Adapter 扩展，不做动态插件。
- 同一供应商支持多 Credential。
- 一个 Model Deployment 只对应一个 Operation；同连接多用途使用多条 Deployment。
- Capability、BillingScheme、参数、限流与端点都属于该 Deployment Operation。
- V1 标准 Operation 强类型；业务用途通过 Route 数据扩展。
- 异步媒体通过 `poll_media` 延续，Realtime 通过 `open_realtime` 打开会话。
- Prompt 版本发布后不可变。
- 控制面以不可变 `ControlPlaneSnapshot` 版本整体热切换。
- 每次调用记录 Invocation + Attempt，secret 永不落账本。
- 计费使用强类型 `BillingScheme`，缺价时 fail closed。
- 预算与调用账本使用独立事务，不在业务事务内发起供应商请求。
- AI 成为一等可选 Module，宿主只做 typed service 构造与装配。
- AI 依赖平台级 `platform.secrets`，不依赖完整 Integrations Module。
- 成本/配额硬预算使用共享 Postgres `BudgetLedger`。
- 多实例精确 RPM/TPM 限流依赖分布式 Admission Adapter；本地实现不伪装成全局。

