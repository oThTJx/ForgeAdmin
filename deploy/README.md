---
audience: developer
status: active
title: Deploy
---

# Deploy

| File | Purpose |
|------|---------|
| `compose.yml` | Full stack (Postgres, Redis, API, web) |
| `Dockerfile.api` | Release image for `forge-admin-server` |
| `Dockerfile.web` | SPA image (pnpm → Vite → nginx) |
| `nginx-spa.conf` | SPA nginx template (`/api/` → `api:3020`, `/realtime/` WS upgrade, CSP, fallback) |
| `Jenkinsfile` | Jenkins gate → `scripts/ci.sh` |

From repo root (recommended):

```bash
cp .env.example .env   # set secrets
docker compose up -d --build
```

Root `docker-compose.yml` includes `deploy/compose.yml`. Build context is always the repository root.

| Service | Port | Notes |
|---------|------|-------|
| `web` | 5180 | Ant Design Pro (product UI) |
| `api` | 3020 | forge-admin-server |

Optional AI assistant (menu **AI 助手** + `POST /admin/assistant/chat`):

```bash
# .env
FORGE_CARGO_FEATURES=assistant
# OPENAI_API_KEY=sk-...   # or configure 基础设施 → AI 提供商 after login
docker compose up -d --build api web
```

The API image runs `node scripts/kb/index-docs.mjs` during the Docker build. It
indexes audienced Markdown under `docs/` and writes the generated, Git-ignored
artifact under `scripts/kb/out/`, which is then copied into the runtime image.
Rebuild the API image after changing documentation content or audience front
matter.

## Realtime proxy (SSE / WSS)

Forge binds plain HTTP/`ws://` on the API listener. Terminate **WSS** TLS at nginx,
Caddy, or a load balancer in front of `api:3020`. Forge does not ship certificates.

Minimum reverse-proxy requirements:

| Concern | Requirement |
|---------|-------------|
| Protocol | HTTP/1.1 (or HTTP/2 with WebSocket) to the upstream |
| Upgrade | Forward `Upgrade` and `Connection` for `/realtime/ws` (and any app WS routes) |
| Timeouts | Long `proxy_read_timeout` / `proxy_send_timeout` for idle WS heartbeats (defaults ~90s idle) |
| SSE | Disable response buffering for `text/event-stream` (Forge sets `X-Accel-Buffering: no`; also `proxy_buffering off` in nginx) |
| Origin | Keep Forge Origin checks (`FORGE_WS_ALLOWED_ORIGINS` or same-origin). TLS offload does not replace them |
| Forwarded headers | Do not blindly trust `X-Forwarded-Host` for Origin; only enable trusted-proxy rewriting when the edge is locked down |

Example nginx snippet (edge TLS omitted):

```nginx
location /realtime/ws {
    proxy_pass http://api:3020;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $http_host;
    proxy_read_timeout 3600s;
    proxy_send_timeout 3600s;
}

location / {
    proxy_pass http://api:3020;
    proxy_http_version 1.1;
    proxy_buffering off;          # SSE / long streams
    proxy_set_header Host $host;
    proxy_set_header X-Accel-Buffering no;
}
```
