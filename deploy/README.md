# Deploy

| File | Purpose |
|------|---------|
| `compose.yml` | Full stack (Postgres, Redis, API, web) |
| `Dockerfile.api` | Release image for `forge-admin-server` |
| `Jenkinsfile` | Jenkins gate → `scripts/ci.sh` |

From repo root (recommended):

```bash
cp .env.example .env   # set secrets
docker compose up -d --build
```

Root `docker-compose.yml` includes `deploy/compose.yml`. Build context is always the repository root.
