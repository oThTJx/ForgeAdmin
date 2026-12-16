---
audience: developer
status: active
title: Content (pages, banners, announcements)
---

# Content (pages, banners, announcements)

`forge.module.cms` provides lightweight, tenant-scoped content with a single
kind-tagged table (`cms_content`).

## Model

| Field | Notes |
|-------|-------|
| `kind` | `page` / `banner` / `announcement` |
| `slug` | lowercase letters/digits/`-`/`_`, unique per `(tenant, kind)` |
| `title`, `body` | Body is plain text/Markdown owned by the caller |
| `image_url`, `link_url` | Banner image and target link |
| `sort` | Ascending order within a kind |
| `status` | `draft` / `published` / `archived` |
| `starts_at_unix_ms`, `ends_at_unix_ms` | `0` means unbounded |
| `tenant_id` | `NULL` = global; published by platform operators |
| `version` | Incremented on every write |

Publication requires `status = published` **and** the current time inside the
optional window.

## HTTP

The route catalog in code is authoritative; the list below is a summary.

Admin (permissions `cms.access` / `cms.manage`):

- `GET|POST /admin/cms/content`
- `POST /admin/cms/content/{id}/status`
- `DELETE /admin/cms/content/{id}`

Public reads (global content only):

- `GET /content/{kind}`
- `GET /content/{kind}/{slug}`

Member reads (tenant content + global fallback, Bearer `MemberPrincipal`):

- `GET /member/content/{kind}`
- `GET /member/content/{kind}/{slug}`

Member routes are contributed only when `forge.module.member` is enabled.

## Tenancy and writes

Tenant operators see their tenant rows plus global rows and can only modify
their own rows. Platform operators without a tenant context manage global
content; with a tenant context they manage that tenant. Tenant deletion and
status changes follow the same guard.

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
