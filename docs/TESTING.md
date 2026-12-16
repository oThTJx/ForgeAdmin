---
audience: developer
status: active
title: Testing and evidence
---

# Testing and evidence

Forge uses layered verification because a change can affect contracts, runtime
behavior, product wiring, frontend schema, or deployment. Run the smallest
relevant suite first, then the gates required by the change scope.

Normative implementation rules remain in [`STANDARDS.md`](STANDARDS.md). This
document explains how to prove that a change satisfies them.

## Test layers

| Layer | Typical command | Purpose |
|-------|-----------------|---------|
| Format and lint | `cargo fmt --all --check`; `cargo clippy ...` | Mechanical correctness |
| Unit / contract | `cargo test -p <crate>` | Typed behavior and edge cases |
| Host integration | `cargo test -p forge-admin-server --tests` | Profile, assembly, and request wiring |
| PostgreSQL integration | ignored suites with `FORGE_DATABASE_URL` | Real migrations, locks, rows, jobs, runs |
| Frontend | `pnpm lint typecheck test build` | Spec, UI, accessibility, and packaging |
| Structural gates | standards, dependency, registry, strip matrix | Composition and ownership honesty |
| AI deterministic evals | `node scripts/model-eval|model-conformance/... --dry-run` | Route/tool fixtures and adapter coverage |
| Assistant load / chaos | `scripts/load-assistant.*` / `scripts/assistant-chaos.*` (`--dry-run`) | Compile-only by default; full run opt-in |
| AI release gate | `.github/workflows/ai-gates.yml` | Eval + series + docs + conformance; red blocks merge |
| End-to-end | Admin stack and Playwright/API smoke | Browser and multi-process behavior |

## Fast baseline

Run this before opening a pull request for ordinary product changes:

```powershell
cargo fmt --all --check
cargo check -p forge-admin-server
pnpm lint
pnpm typecheck
pnpm test
pnpm build
node scripts/check-docs-links.mjs
```

For a larger Rust change, also run:

```powershell
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

## Change-focused suites

Use the relevant rows rather than waiting for the full CI pipeline:

| Change | Focused evidence |
|--------|------------------|
| Kernel lifecycle | `cargo test -p forge-kernel` |
| Contracts / query plans | `cargo test -p forge-contracts` |
| Bundle / Profile / seams | `cargo test -p forge-compose`; `--check-profile` |
| Auth / sessions / MFA | `cargo test -p forge-auth` and targeted auth tests |
| Admin CRUD / scope / SQL | `cargo test -p forge-admin-runtime` |
| Jobs | `cargo test -p forge-jobs` |
| Events / outbox | `cargo test -p forge-events` and PostgreSQL outbox tests |
| Agent runtime | `cargo test -p forge-agent` and adapter suites |
| Assistant / KB | `cargo test -p forge-assistant --features kb` (MemoryKb suite); `--features postgres` for PG store/docs |
| Durable runs | `cargo test -p forge-run --features postgres` |
| Admin host wiring | `cargo test -p forge-admin-server --tests` |
| Frontend resource derivation | `pnpm test` in `apps/forge-admin/web` |
| Admin schema drift | `export-admin-schema` plus `generate:admin-spec` |

## Module and composition gates

After adding or removing a Module:

```powershell
node scripts/check-modules.mjs
powershell -File scripts/check-dep-edges.ps1
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-registry-matrix.ps1
powershell -File scripts/check-strip-matrix.ps1
```

If a twin Bash script is available, CI prefers the PowerShell implementation on
Windows and runs the Bash implementation on Linux.

When adding a Module shape, run the authoring fixtures:

```powershell
powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario AllFixtures
```

The `incomplete` fixture is intentionally negative. `AllFixtures` verifies that
expected structural failures occur and valid shapes pass.

## PostgreSQL integration

Use a disposable database. Do not point integration tests at production.

```powershell
$env:FORGE_DATABASE_URL = "postgres://postgres:<password>@127.0.0.1:5432/forge_test"
cargo test -p forge-data-postgres -- --ignored
cargo test -p forge-admin-runtime --test pg_audit_log -- --ignored
cargo test -p forge-jobs --test pg_job_queue -- --ignored
```

Some suites soft-skip when the connection string is absent, while CI's
PostgreSQL job treats the connection as required. Module-level cross-backend
contract tests use `FORGE_TEST_DATABASE_URL`; host suites use
`FORGE_DATABASE_URL`. Read the summary; a skipped suite is not integration
evidence.

## Frontend and schema drift

The committed Admin schema is derived from the active Modules. After changing an
Admin resource or menu:

```powershell
cargo run -p forge-admin-server --bin export-admin-schema -- apps/forge-admin/web/src/spec/admin-schema.json
pnpm -C apps/forge-admin/web generate:admin-spec
pnpm -C apps/forge-admin/web test
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-frontend-isolation.ps1
```

Use the same Cargo features as the running host (keep the default feature set;
`--no-default-features` must list the modules you actually export). The schema
checksum in `apps/forge-admin/web/src/runtime/manifest.ts` must match the
exported schema and `/admin/meta` `artifact_checksum`.

## AI evaluation

Deterministic AI suites are part of normal CI. They do not require a live model:

```powershell
node scripts/model-eval/run.mjs --dry-run
node scripts/model-conformance/run.mjs --dry-run
node scripts/ai-eval/run-assistant-eval.mjs --dry-run
node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression
node scripts/agent-eval/run-agent-eval.mjs --dry-run
node scripts/agent-eval/run-agent-eval.mjs --fail-on-regression
node scripts/check-agent-runtime-boundaries.mjs
node scripts/kb/index-docs.mjs
cargo test -p forge-model --test streaming --test execute
cargo test -p forge-assistant -p forge-module-assistant
cargo test -p forge-admin-server --features module-assistant --test profile_assistant --test assistant_runtime
cargo test -p forge-admin-server --features module-ai --test ai_strip_matrix --test ai_e2e
```

`scripts/ai-eval/fixtures/assistant-runtime.json` is the provider-free runtime
matrix (approval, lease, stream governance, tenant isolation). Structured
fixtures under `scripts/ai-eval/fixtures/*.json` use `{ name, input, expected }`
(see `critical-refund.json`). `--fail-on-regression` exits nonzero on any
critical mismatch and prints a JSON summary. Cargo tests own the executable
assertions; the Node gate checks fixture completeness and local regression.
Release CI wiring for these gates is Plan D Task D5 (`.github/workflows/ai-gates.yml`).

Live-model runs are optional evidence, never a substitute for denial,
approval, idempotency, and side-effect assertions.

For a model or purpose-routing change, record:

- previous and new model ids
- purpose(s) affected
- fallback chain
- eval fixture result
- latency/cost sample when available
- republish control-plane snapshot after Admin AI edits; empty-DB bootstrap only

## Full CI

`scripts/ci.sh` is the release-facing aggregate. It runs supported-version
checks, architecture and dependency gates, Rust tests, schema drift, security
audit, frontend build, module/registry checks, Compose validation, smoke tests,
and shell syntax checks.

Run the closest available local equivalent when preparing a release:

```powershell
powershell -File scripts/check-platform-baseline.ps1
powershell -File scripts/check-supported-versions.ps1
powershell -File scripts/security-audit.ps1
node scripts/check-docs-links.mjs
powershell -File scripts/check-standards.ps1
```

## AI release gate

A missing assistant SLO series or a critical eval regression fails the release
gate. Locally:

```powershell
node scripts/check-docs-claims.mjs --require-series
node scripts/check-docs-claims.mjs
node scripts/check-docs-links.mjs
node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression
node scripts/agent-eval/run-agent-eval.mjs --fail-on-regression
node scripts/model-conformance/run.mjs --dry-run
```

CI workflow: `.github/workflows/ai-gates.yml` (Postgres service, Rust/Node/pnpm
matrix aligned with `ci.yml`, 20 minute timeout, eval JSON artifact).

## Assistant load and chaos

Dry-run is the default safety path (no database, no process kill):

```powershell
pwsh -File scripts/load-assistant.ps1 -DryRun
pwsh -File scripts/assistant-chaos.ps1 -DryRun
# bash twins:
# bash scripts/load-assistant.sh --dry-run
# bash scripts/assistant-chaos.sh --dry-run
```

Expected dry-run envelope: compiles `forge-bench` `--bench assistant_turn`,
prints `load-assistant dry-run OK` / `assistant-chaos dry-run OK`, exit 0.

Full load requires `FORGE_LOAD_ALLOW=1` and runs the in-memory `assistant_turn`
bench (`--quick`), then prints a JSON summary with `"store":"memory"`.
`-Pg` / `--pg` is reserved and currently **refused** on a full run (needs
`FORGE_DATABASE_URL` but does not switch the bench to Postgres yet). Chaos
requires `FORGE_CHAOS_ALLOW=1` and only targets profiles
`worker|chaos|assistant-chaos`. Full chaos mode is a **scaffold**: it validates
gates and prints the planned fault window; it does not inject provider faults
or kill PIDs. Recovery counts belong on `forge_assistant_recovery_total` (see
`docs/ops/DASHBOARDS.md`) once injection lands.

KB unit suite (no Postgres): `cargo test -p forge-assistant --features kb --test kb`.

## Evidence quality

A useful evidence record answers four questions:

1. What exact command was run?
2. What environment did it require?
3. What result did it produce?
4. What remains unverified?

Do not report “tests pass” from a skipped suite, a dry-run that did not compile
the changed path, or a subset that excluded the failing feature.

## Verification messaging gates

Run these before closing email/SMS verification changes:

```powershell
cargo test -p forge-module-messaging-api
cargo test -p forge-module-member
cargo test -p forge-module-integrations
cargo test -p forge-messaging-smtp
cargo test -p forge-messaging-sms
cargo test -p forge-admin-server --test member_verification
cargo test -p forge-admin-server --test verification_delivery
pnpm --filter forge-admin-web test -- verification-policy
```

Ordinary tests cover provider request signing with fixed vectors,
allowlist/test-mode selection, test-only member restrictions, chained-PostgreSQL
rate-limit semantics, and the absence of compatibility routes/tables. Live
Aliyun, Tencent, and SMTP delivery must use dedicated test credentials and
recipients and be reported separately.

## Outbound campaign messaging gates

Run these before closing SMS/email campaign pipeline, template, consent, or
Admin UI changes:

```powershell
cargo test -p forge-module-messaging-api -p forge-module-messaging `
  -p forge-messaging-smtp -p forge-messaging-sms -p forge-module-member `
  -p forge-module-integrations -p forge-admin-server
pnpm --filter forge-admin-web run lint
pnpm --filter forge-admin-web run typecheck
pnpm --filter forge-admin-web run test
pnpm --filter forge-admin-web run build
pnpm --filter forge-admin-web run check:layers
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

Focused suites: `--test sms_marketing`, `--test fanout`, `--test consent`,
`--test delivery_pipeline`, `--test unsubscribe_http`, `--test templates`, and
web `tests/messaging/`. Confirm transports never log full addresses, codes, or
unsubscribe tokens.

## Payment architecture gates

Run the focused provider and domain suites before closing payment changes:

```powershell
cargo test -p forge-module-payment-api
cargo test -p forge-module-payment
cargo test -p forge-payment-wechat
cargo test -p forge-payment-alipay
cargo test -p forge-module-crm
cargo test -p forge-module-integrations
cargo test -p forge-module-payment --test native_flow
cargo test -p forge-admin-server --test payment_operations
pnpm --filter forge-admin-web test -- payment
pnpm --filter forge-admin-web typecheck
node scripts/check-admin-frontends.mjs
```

Provider contract tests use injected HTTP transports and generated RSA
fixtures. Live merchant tests are opt-in and must be reported separately from
ordinary CI evidence.

Live tests skip unless both `FORGE_PAYMENT_LIVE=1` and the provider-specific
test credentials are present:

- `FORGE_WECHAT_PAY_TEST_*` uses a dedicated test merchant and creates a
  minimum-value real Native payment. Never point it at production.
- `FORGE_ALIPAY_PAY_TEST_*` queries a known sandbox/order number and requires a
  test application, seller, private key, and verification public key.

Ordinary CI must report these as explicit skips, not as verified provider
transactions.

The live files are marked `#[ignore]`. Run them only in a dedicated environment
with `cargo test -p <adapter> --test live_provider -- --ignored` after setting
the explicit gate and credentials.
