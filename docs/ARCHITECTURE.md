# Architecture（一页）

Forge = **可裁剪 Kernel** + **产品 host（Forge Admin）** + **核心能力模块** + **可选业务扩展**。

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Product: apps/forge-admin (server + 5 shells + host extensions)        │
│ Capabilities: crates/capabilities/{system,task,storage}                │
│ Host extensions: apps/forge-admin/extensions/{orders,crm}              │
│ Extension infra: crates/extensions/{api,host,remote}                   │
├──────────────┬──────────────┬──────────────────┬─────────────────────┤
│ forge-web    │ forge-auth   │ forge-admin-runtime │ forge-jobs         │
│ forge-data   │ forge-agent  │ forge-contracts     │ forge-obs / events │
│ forge-workflow (engine-neutral) + Temporal adapter (optional)          │
├──────────────┴──────────────┴─────────────────────┴───────────────────┤
│ Kernel: forge-kernel (core · di · lifecycle · module · config · ctx)   │
├──────────────────────────────────────────────────────────────────────┤
│ Adapters: axum · postgres · oidc/saml · agent-rig · obs-langfuse(OTLP) │
│ Frontend SDK: packages/admin-{spec,core,react,vue}                     │
│ examples/* + templates/* = slices / scaffolds（非产品入口）            │
└──────────────────────────────────────────────────────────────────────┘
```

## Contracts / runtimes / adapters

| Layer | Owns | Does not own |
|-------|------|--------------|
| `forge-contracts` | Stable DTOs (Admin spec, Agent run, jobs enqueue, events, obs) | I/O |
| `crates/runtime/*` | Capability behavior (authz, queues, agent runner, Admin CRUD) | Product wiring |
| `crates/adapters/*` | Drivers (Postgres, Axum, Temporal, Rig, OTLP) | Business rules |
| `apps/forge-admin/server` | Module + ExtensionHost assembly, migrations, OpenAPI | Framework internals |

## Process roles

- **API** — HTTP Admin + system routes; may embed a worker for demos.
- **Worker** — claims jobs (`forge-jobs`); templates/`worker-service` starts no HTTP.
- **Scheduler** — UTC cron → enqueue; never bypasses unique job keys.
- **Remote extension** — capability-token isolated process; host applies migrations.

## Frontend

Five interchangeable shells (`web`, `web-shadcn`, `web-vben`, `web-soybean`, `web-tailadmin`) depend on shared `packages/admin-*` only. No cross-app imports; no local `src/admin-core` / `src/admin-vue` duplicates. See [FRONTENDS.md](FRONTENDS.md).

## Persistence & observability

- Product host requires Postgres (`FORGE_DATABASE_URL`) + versioned `Migrator`.
- Traces: W3C context through jobs/agent; Langfuse via OTLP only (no embedded UI/DB).
- Workflow: engine-neutral contracts; Temporal is an optional adapter.

## Realtime (SSE / WebSocket / WSS)

- Transport-neutral contracts live in `forge-web` (`ResponseBody::Stream` / `Upgrade`,
  `SseEvent`, `WebSocketHandler`). Axum `ws` types stay inside `forge-web-axum`.
- Product demo route: authenticated `GET /realtime/ws` (session cookie or Bearer) with
  `OriginPolicy` checked before upgrade.
- Default Origin policy is **same-origin** (request `Host` vs `Origin`). Override with
  comma-separated absolute origins in `FORGE_WS_ALLOWED_ORIGINS`.
- Forge listens for plain `ws://` / HTTP on the private bind. **WSS TLS terminates at a
  reverse proxy or load balancer** — Forge does not manage certificates. Origin checks
  still apply after TLS termination.
- Proxy checklist: HTTP/1.1 (or HTTP/2 with WebSocket support), forward `Upgrade` /
  `Connection`, long websocket read/write timeouts, and disable SSE buffering
  (`X-Accel-Buffering: no` is set by Forge; nginx `proxy_buffering off` for
  `text/event-stream`). Do not trust `X-Forwarded-Host` for Origin unless you also
  terminate and sanitize forwarded headers intentionally.

## Application layout

Hosts and templates follow a Laravel-Rust-inspired shape (`src/app.rs`,
`http/`, `jobs/`, `events/`, `listeners/`, `database/migrations.rs`,
`database/seeders/`) without adopting ORM `models/`, Inertia `resources/`, or
SSR directories. Platform ownership stays under `crates/`. See
[APPLICATION-LAYOUT.md](APPLICATION-LAYOUT.md).

## Boundaries

- `crates/**` 不得依赖 `apps/**`
- 核心能力模块不得依赖扩展基础设施或业务扩展
- 远程扩展不得获得 `DATABASE_URL` / `PgPool`
- 校验：`scripts/check-dep-edges.ps1` · `scripts/check-standards.ps1` · `scripts/security-audit.ps1`

**产品入口**：[apps/forge-admin](../apps/forge-admin/README.md)  
**布局**：[APPLICATION-LAYOUT.md](APPLICATION-LAYOUT.md) · **升级**：[UPGRADING.md](UPGRADING.md) · **安全**：[security/THREAT-MODEL.md](security/THREAT-MODEL.md) · **路线图**：[ROADMAP.md](ROADMAP.md)
