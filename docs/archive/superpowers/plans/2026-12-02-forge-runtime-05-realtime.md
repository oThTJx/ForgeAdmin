> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# SSE And WebSocket Realtime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Add authenticated SSE and WebSocket support through the existing Forge router and Axum adapter, including safe WSS deployment behavior.

**Architecture:** `forge-web` gains transport-neutral stream and WebSocket contracts. `forge-web-axum` owns Axum `ws` types, upgrade transport, compression exclusions, and connection shutdown. Business code never imports Axum channel types.

**Tech Stack:** Rust 1.85, Axum 0.8 `ws`, Tokio, futures/stream utilities, tokio-tungstenite for tests.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- No second HTTP server/router/middleware system.
- Business handlers use only `forge-web` types.
- Browser WebSocket auth uses the HttpOnly session cookie; Bearer remains available for native clients.
- Same-origin WebSocket requests are required unless an explicit origin is configured.
- WSS TLS terminates at a reverse proxy/load balancer.
- SSE is not compressed and is closed during graceful shutdown.
- Default WebSocket message limit is 1 MiB, heartbeat 30 seconds, idle 90 seconds.

## Review Focus

- A cross-site page opens an authenticated WebSocket using the victim's cookie.
- An SSE response is buffered by compression and never reaches the client.
- An upgrade request is read as a normal body and times out.
- A client sends an oversized frame and exhausts host memory.
- Graceful shutdown waits forever for open sockets.

These are asserted in Tasks 1-5.

---

### Task 1: Add Streaming Response And SSE Encoding

**Files:**
- Create: `crates/runtime/forge-web/src/stream.rs`
- Create: `crates/runtime/forge-web/src/sse.rs`
- Modify: `crates/runtime/forge-web/src/response.rs`
- Modify: `crates/runtime/forge-web/src/lib.rs`
- Modify: `crates/runtime/forge-web/src/idempotency.rs`
- Modify: `crates/runtime/forge-web/Cargo.toml`
- Test: `crates/runtime/forge-web/tests/streaming.rs`

**Interfaces:**

```rust
pub type ByteStream =
    Pin<Box<dyn Stream<Item = Result<Bytes, WebError>> + Send + 'static>>;

pub enum ResponseBody {
    Empty,
    Bytes(Bytes),
    Stream(ByteStream),
    Upgrade(WebUpgrade),
}

pub struct SseEvent {
    pub id: Option<String>,
    pub event: Option<String>,
    pub data: Bytes,
    pub retry: Option<Duration>,
}

impl WebResponse {
    pub fn sse(stream: Pin<Box<dyn Stream<Item = Result<SseEvent, WebError>>
        + Send + 'static>>) -> Self;
}
```

- [x] **Step 1: Write failing stream/SSE tests**

Assert exact event framing, multiline data, optional ID/retry, headers, ordered chunks, and
source-error forwarding. Assert idempotency refuses to store `Stream`/`Upgrade` responses.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-web --test streaming`

Expected: FAIL because streaming and SSE types do not exist.

- [x] **Step 3: Implement streaming and SSE**

Remove `Clone`/`Debug` from response types if the one-shot stream contract requires it. Add
`ResponseBody::is_replayable()` so idempotency releases keys for non-replayable bodies.
Set `text/event-stream`, `no-store`, and `X-Accel-Buffering: no`.

- [x] **Step 4: Run tests to verify pass**

Run:

```powershell
cargo test -p forge-web --test streaming
cargo test -p forge-web --test idempotency
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-web/src/stream.rs crates/runtime/forge-web/src/sse.rs crates/runtime/forge-web/src/response.rs crates/runtime/forge-web/src/lib.rs crates/runtime/forge-web/src/idempotency.rs crates/runtime/forge-web/Cargo.toml crates/runtime/forge-web/tests/streaming.rs Cargo.lock
git commit -m "feat: add streamed and sse responses"
```

### Task 2: Add Transport-Neutral WebSocket Contracts

**Files:**
- Create: `crates/runtime/forge-web/src/websocket.rs`
- Modify: `crates/runtime/forge-web/src/lib.rs`
- Modify: `crates/runtime/forge-web/src/extensions.rs`
- Modify: `crates/runtime/forge-web/src/response.rs`
- Test: `crates/runtime/forge-web/tests/websocket_contract.rs`

**Interfaces:**

```rust
pub type WebSocketFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, WebError>> + Send + 'a>>;

pub enum WebSocketMessage {
    Text(String),
    Binary(Bytes),
    Close,
}

pub trait WebSocketConnection: Send {
    fn recv<'a>(&'a mut self) -> WebSocketFuture<'a, Option<WebSocketMessage>>;
    fn send<'a>(&'a mut self, message: WebSocketMessage) -> WebSocketFuture<'a, ()>;
    fn close<'a>(&'a mut self) -> WebSocketFuture<'a, ()>;
}

pub trait WebSocketHandler: Send + Sync + 'static {
    fn call<'a>(&'a self, socket: Box<dyn WebSocketConnection>)
        -> WebSocketFuture<'a, ()>;
}

pub struct WebSocketUpgrade { /* port from adapter */ }

impl WebSocketUpgrade {
    pub fn accept(
        self,
        handler: Arc<dyn WebSocketHandler>,
    ) -> WebResponse;
}
```

`WebUpgrade` stores an opaque `Box<dyn Any + Send>` using
`WebUpgrade::new<T: Send + 'static>(T)` and `into_inner::<T>()`.

- [x] **Step 1: Write failing contract tests**

Use a fake upgrade port and fake connection to assert one-time accept, text/binary forwarding,
and duplicate accept returning `400`.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-web --test websocket_contract`

Expected: FAIL because WebSocket contracts do not exist.

- [x] **Step 3: Implement the contracts**

Expose the upgrade port through `Extensions` as `Arc<dyn WebSocketUpgradePort>`. Keep
`WebSocketUpgrade` as a `FromRequestParts` extractor and never expose adapter channel types.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-web --test websocket_contract`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-web/src/websocket.rs crates/runtime/forge-web/src/lib.rs crates/runtime/forge-web/src/extensions.rs crates/runtime/forge-web/src/response.rs crates/runtime/forge-web/tests/websocket_contract.rs
git commit -m "feat: add websocket web contracts"
```

### Task 3: Implement Axum Streaming, Upgrade, And Shutdown

**Files:**
- Modify: `crates/adapters/forge-web-axum/Cargo.toml`
- Create: `crates/adapters/forge-web-axum/src/realtime.rs`
- Modify: `crates/adapters/forge-web-axum/src/lib.rs`
- Test: `crates/adapters/forge-web-axum/tests/realtime.rs`

**Interfaces:**

```rust
pub struct RealtimeLimits {
    pub max_message_bytes: usize,
    pub heartbeat: Duration,
    pub idle_timeout: Duration,
    pub outbound_queue: usize,
}

pub struct ConnectionRegistry { /* active upgrade handles */ }
```

- [x] **Step 1: Write failing adapter tests**

Start a real listener and use a test HTTP client for SSE. Use `tokio-tungstenite` for
WebSocket text/binary, oversized message, idle close, and server shutdown close.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-web-axum --test realtime`

Expected: FAIL because stream/upgrade conversion is unsupported.

- [x] **Step 3: Implement adapter conversion**

Enable Axum `ws`. Convert `ByteStream` to `Body::from_stream`. Detect upgrade requests before
body reads, install an `AxumWebSocketUpgradePort`, terminate upgrade only when the handler
returns `ResponseBody::Upgrade`, and register the socket for shutdown. Exclude
`text/event-stream` and upgrades from compression.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-web-axum --test realtime`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/adapters/forge-web-axum/Cargo.toml crates/adapters/forge-web-axum/src/realtime.rs crates/adapters/forge-web-axum/src/lib.rs crates/adapters/forge-web-axum/tests/realtime.rs Cargo.lock
git commit -m "feat: add axum realtime transport"
```

### Task 4: Add Origin Policy And Host Configuration

**Files:**
- Create: `crates/runtime/forge-web/src/origin.rs`
- Modify: `crates/runtime/forge-web/src/lib.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `.env.example`
- Test: `crates/runtime/forge-web/tests/origin.rs`
- Test: `apps/forge-admin/server/src/config.rs`
- Test: `apps/forge-admin/server/tests/realtime_auth.rs`

**Interfaces:**

```rust
pub struct OriginPolicy { /* same-origin or explicit allowed origins */ }

impl OriginPolicy {
    pub fn same_origin() -> Self;
    pub fn allow(origins: impl IntoIterator<Item = String>) -> Result<Self, WebError>;
    pub fn check(&self, origin: Option<&HeaderValue>, host: Option<&HeaderValue>)
        -> Result<(), WebError>;
}
```

- [x] **Step 1: Write failing origin tests**

Assert matching ASCII host succeeds, missing/foreign Origin fails, explicit HTTPS origin
succeeds, malformed origins fail config, and forwarded headers are not trusted unless host
config enables it. Add a real listener test with `AuthSessionMiddleware::required()` plus the
host WebSocket route: a valid `forge_session` cookie upgrades, a missing/invalid cookie returns
`401`, and a foreign Origin returns `403` before upgrade.

- [x] **Step 2: Run tests to verify failure**

Run:

```powershell
cargo test -p forge-web --test origin
cargo test -p forge-admin-server --bin forge-admin
cargo test -p forge-admin-server --test realtime_auth
```

Expected: FAIL because origin policy and configuration are absent.

- [x] **Step 3: Implement origin policy and host settings**

Parse `FORGE_WS_ALLOWED_ORIGINS` as comma-separated absolute origins. Default to same origin.
Bind `Arc<OriginPolicy>` in DI and require it in WebSocket routes before `accept`.

- [x] **Step 4: Run tests to verify pass**

Run the two commands from Step 2.

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-web/src/origin.rs crates/runtime/forge-web/src/lib.rs crates/runtime/forge-web/tests/origin.rs apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/tests/realtime_auth.rs .env.example
git commit -m "feat: secure realtime origins"
```

### Task 5: Document WSS Deployment

**Files:**
- Modify: `docs/ARCHITECTURE.md`
- Modify: `docs/UPGRADING.md`
- Modify: `deploy/README.md`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Produces reverse-proxy requirements for HTTP/1.1 upgrade, `Upgrade`/`Connection` headers,
  websocket timeouts, and trusted forwarded headers.

- [x] **Step 1: Add the deployment checklist**

Document that WSS TLS terminates at the edge, Forge does not manage certificates, Origin checks
still apply, and SSE buffering must be disabled.

- [x] **Step 2: Verify references**

Run: `rg -n "WSS|Upgrade|X-Accel-Buffering|FORGE_WS_ALLOWED_ORIGINS" docs deploy CHANGELOG.md`

Expected: all required deployment concepts are present.

- [x] **Step 3: Commit**

```bash
git add docs/ARCHITECTURE.md docs/UPGRADING.md deploy/README.md CHANGELOG.md
git commit -m "docs: publish realtime deployment guidance"
```
