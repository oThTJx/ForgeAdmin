---
audience: maintainer
status: active
title: Supported versions
---

# Supported versions

Canonical matrix for Forge platform releases. CI and
`scripts/check-supported-versions` assert these pins stay aligned with
`Cargo.toml`, `package.json`, and deploy images.

| Component | Minimum | Current / CI default | Notes |
|-----------|---------|----------------------|-------|
| Rust | **1.98** (`rust-version`) | stable (CI) | Edition 2021; CI exercises 1.98 with `--workspace --all-targets --all-features`. OpenDAL 0.60 and SQLx 0.9.1 are the current storage/database adapters. |
| PostgreSQL | **15** | **16** (`postgres:16`) | Product host requires Postgres |
| Redis | **7** | **7-alpine** | Session / rate-limit auxiliary |
| Node.js | **20.19** | **22** (CI) | Frontend build + Admin SDK; Vite 8 and Vitest 5 require a modern Node runtime. |
| pnpm | **11.22** | **11.22.0** (`packageManager`) | Corepack-managed |
| Frontend | React 19 / Ant Design 6 / ProComponents 3 | Vite 8, Vitest 5, TypeScript 6 | `apps/forge-admin/web`; no Ant Design 5 compatibility patch |
| Browsers | last 2 Chrome / Firefox / Edge; Safari 16+ | Playwright Chromium in e2e | No IE |
| Temporal (optional) | Server **1.22+** | adapter-tested against SDK-compatible 1.x | Engine-neutral contracts; adapter only |
| Langfuse (optional) | Cloud / self-host via **OTLP** | `forge-obs-langfuse` | No embedded Langfuse DB/UI |

## Platform API

- `PLATFORM_API_VERSION` = `1.0.0` (`forge-contracts`)
- Composition = Module / Bundle / Profile (`forge-compose`, ADR-021)
- Admin spec = Stable **v1** (`ADMIN_SPEC_VERSION = 1`)
- Agent run format = **2** (`AGENT_RUN_FORMAT`)

## Support policy

- **Minimum** versions receive security and contract fixes until the next major
  platform bump.
- Dropping a minimum requires a changelog entry and `docs/UPGRADING.md` note.
- Optional Temporal/Langfuse versions are best-effort adapters; core CI does not
  require live Temporal/Langfuse clusters.
