---
audience: developer
status: active
title: Content (pages, banners, announcements)
---

# Content (pages, banners, announcements)

`forge.module.cms` provides lightweight, TenantProduct-scoped content with a single
kind-tagged table (`cms_content`). Every row belongs to one stable product instance.

## Model

| Field | Notes |
|-------|-------|
| `kind` | `page` / `banner` / `announcement` |
| `slug` | lowercase letters/digits/`-`/`_`, unique per `(tenant_product_id, kind)` |
| `title`, `body` | Body is plain text/Markdown owned by the caller |
| `image_url`, `link_url` | Banner image and target link |
| `sort` | Ascending order within a kind |
| `status` | `draft` / `published` / `archived` |
| `starts_at_unix_ms`, `ends_at_unix_ms` | `0` means unbounded |
| `tenant_id` | owning tenant (single mode uses `default`) |
| `tenant_product_id` | stable product instance (`{tenant}:{product}`), defaults from `app.tenant_product_id` |
| `version` | Incremented on every write |

Publication requires `status = published` **and** the current time inside the
optional window.

## HTTP

The route catalog in code is authoritative; the list below is a summary.

Admin (permissions `cms.access` / `cms.manage`):

- `GET|POST /admin/cms/content`
- `POST /admin/cms/content/{id}/status`
- `DELETE /admin/cms/content/{id}`

Public reads (require `X-Forge-Tenant-Product` header validated as an active instance; no global fallback):

- `GET /content/{kind}`
- `GET /content/{kind}/{slug}`

Member reads (Bearer `MemberPrincipal` + required `X-Forge-Tenant-Product`; instance tenant must match the member tenant):

- `GET /member/content/{kind}`
- `GET /member/content/{kind}/{slug}`

Member routes are contributed only when `forge.module.member` is enabled.

## Tenancy and writes

Admin writes execute in the product shell and are stamped with the tenant and
stable `tenant_product_id`; missing product context fails closed. Platform
global content (`tenant_id IS NULL`) is removed. Tenant deletion and status
changes follow the same guard.

## UI

The Admin page (`content.cms`) has three tabs (pages, banners, announcements)
with search, status filter, publish/unpublish, delete and a create/edit modal
including an optional publish window. Images are URLs (upload through storage).

## Enablement

Enabled for the default Admin profile through `bundles/commerce.bundle.toml`
(`module-cms` is a default server feature). Other profiles need the Cargo
feature plus a Bundle row. Regenerate Admin schema/active keys for the profile
so `content.cms` activates.

Verify: `cargo test -p forge-module-cms` and
`node scripts/check-admin-frontends.mjs`.
