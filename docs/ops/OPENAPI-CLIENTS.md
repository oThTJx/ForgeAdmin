---
audience: operator
status: active
title: OpenAPI product and clients
---

# OpenAPI product and clients

## Source of truth

- Catalog shards: `apps/forge-admin/server/src/openapi/` (`auth` / `admin_crud` / `ops`)
- Verified at boot against assembled routes (`OpenApiBuilder` + orphan check)
- Served at `/openapi.json` when docs are exposed (`FORGE_EXPOSE_DOCS`; default
  on for loopback only)
- Swagger UI: `/docs` (same gate)

OpenAPI is **descriptive**. Runtime validation and authz remain authoritative
(`AdminRuntime`, session middleware, Capability policy).

## Export for offline clients

With the Admin stack running on loopback:

```bash
curl -fsS http://127.0.0.1:3020/openapi.json -o openapi.json
```

Or call the in-process builder from tests (`forge-admin-server` openapi coverage
tests). Do not hand-edit a checked-in OpenAPI file as the product contract —
regenerate from the catalog when routes change.

## Client generation (optional)

Any OpenAPI Generator / `openapi-typescript` / rust `progenitor` consumer is fine
**outside** the monorepo product tree. Keep generated clients in a consumer repo
or an ignored local folder — do not revive root `packages/` for them.

Suggested TypeScript flow:

```bash
npx openapi-typescript ./openapi.json -o ./src/api.d.ts
```

Cookie session clients must send credentials (`credentials: "include"`) and
respect CSRF / Origin rules in the threat model. Machine clients should prefer
API keys once that Admin UX is wired ([`ENTERPRISE-AUTH.md`](ENTERPRISE-AUTH.md)).

## Stability

Field-level OpenAPI details are **experimental** per [`STABILITY.md`](../STABILITY.md).
Additive response fields are safe; renames of documented operationIds require a
changelog note.
