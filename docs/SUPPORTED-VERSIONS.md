# Supported versions

Canonical matrix for Forge platform releases. CI and
`scripts/check-supported-versions` assert these pins stay aligned with
`Cargo.toml`, `package.json`, and deploy images.

| Component | Minimum | Current / CI default | Notes |
|-----------|---------|----------------------|-------|
| Rust | **1.88** (`rust-version`) | stable (CI) | Edition 2021; MSRV job exercises 1.88 (`home 0.5.12` floor). Feature `storage-s3` / `--all-features` needs stable (aws-sdk-s3 floor ≈ **1.94.1**); not part of the default-product MSRV. |
| PostgreSQL | **15** | **16** (`postgres:16`) | Product host requires Postgres |
| Redis | **7** | **7-alpine** | Session / rate-limit auxiliary |
| Node.js | **20** | **22** (CI) | Frontend shells + Admin SDK; `package.json` engines `>=20` (local 24+ may warn upstream only; support/CI stay on 20/22) |
| pnpm | **9** | **11.22.0** (`packageManager`) | Corepack-managed |
| Browsers | last 2 Chrome / Firefox / Edge; Safari 16+ | Playwright Chromium in e2e | No IE |
| Temporal (optional) | Server **1.22+** | adapter-tested against SDK-compatible 1.x | Engine-neutral contracts; adapter only |
| Langfuse (optional) | Cloud / self-host via **OTLP** | `forge-obs-langfuse` | No embedded Langfuse DB/UI |

## Platform API

- `PLATFORM_API_VERSION` = `1.0.0` (`forge-contracts`)
- Composition = Module / Bundle / Profile (`forge-compose`, ADR-021)
- Admin spec = Stable **v1** (`ADMIN_SPEC_VERSION = 1`)
- Agent run format = **1** (`AGENT_RUN_FORMAT`)

## Support policy

- **Minimum** versions receive security and contract fixes until the next major
  platform bump.
- Dropping a minimum requires a changelog entry and `docs/UPGRADING.md` note.
- Optional Temporal/Langfuse versions are best-effort adapters; core CI does not
  require live Temporal/Langfuse clusters.
