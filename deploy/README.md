# Deploy

| File | Purpose |
|------|---------|
| `compose.yml` | Full stack (Postgres, Redis, API, 5 web shells) |
| `Dockerfile.api` | Release image for `forge-admin-server` |
| `Dockerfile.web` | Shared SPA image (pnpm workspace → Vite → nginx) |
| `nginx-spa.conf` | SPA nginx template (`/api/` → `api:3020`, CSP, fallback) |
| `Jenkinsfile` | Jenkins gate → `scripts/ci.sh` |

From repo root (recommended):

```bash
cp .env.example .env   # set secrets
docker compose up -d --build
```

Root `docker-compose.yml` includes `deploy/compose.yml`. Build context is always the repository root.

| Service | Port | Shell |
|---------|------|-------|
| `web` | 5180 | Ant Design Pro (default) |
| `web-shadcn` | 5181 | shadcn-admin |
| `web-vben` | 5182 | vue-vben-admin |
| `web-soybean` | 5183 | soybean-admin |
| `web-tailadmin` | 5184 | TailAdmin |

To rebuild only one shell, pass its package name:

```bash
docker compose build web-vben
```
