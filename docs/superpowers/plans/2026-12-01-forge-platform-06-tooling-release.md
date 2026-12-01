# Forge Platform 06: Tooling, Hardening, and Release Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the reworked contracts and runtimes into a usable ecosystem release with CLI diagnostics, extension testing/packaging, remote extension isolation, security/reliability gates, templates, and a supported-version matrix.

**Architecture:** Build tooling on the same system checks and conformance suites used by production startup. Publish only after external-extension, security, performance, and end-to-end acceptance evidence is complete.

**Tech Stack:** Rust 1.85+, Clap, tonic/prost for remote extensions, OpenTelemetry, Playwright, pnpm, Docker, GitHub Actions/Jenkins/Gitee Go, cargo-deny/audit/nextest.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- `forge check` and production startup run the same validation logic.
- Native Rust extensions are compile-time only; dynamic native ABI loading is not promised.
- Remote extensions receive scoped capabilities and no direct database connection.
- Stable public formats have compatibility and migration tests.
- Release gates cover security, migrations, frontend schema drift, Agent resume, and role separation.
- Every accepted design criterion has recorded evidence.

## Review Focus

- CLI check succeeds while startup fails because they use different validation paths.
- A remote extension requests a capability it did not receive and the host accepts it.
- An upgrade changes a generated schema or Agent run format without a migration test.
- A benchmark passes on idle systems but fails under concurrent jobs/authorization.
- Release documentation claims support for a platform not exercised in CI.

---

### Task 1: Expand The Forge CLI

**Files:**
- Modify: `crates/tools/forge-cli/Cargo.toml`
- Modify: `crates/tools/forge-cli/src/main.rs`
- Create: `crates/tools/forge-cli/src/commands/check.rs`
- Create: `crates/tools/forge-cli/src/commands/doctor.rs`
- Create: `crates/tools/forge-cli/src/commands/schema.rs`
- Create: `crates/tools/forge-cli/src/commands/migrate.rs`
- Create: `crates/tools/forge-cli/src/commands/extension.rs`
- Create: `crates/tools/forge-cli/tests/cli.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: Kernel, extension preflight, Admin schema export, migration plan.
- Produces:
  - `forge check`
  - `forge doctor`
  - `forge dev`
  - `forge schema export <path>`
  - `forge migrate plan`
  - `forge migrate check`
  - `forge extension new <path>`
  - `forge extension test <path>`.

- [ ] **Step 1: Write CLI behavior tests**

Test:

- `forge check` exits non-zero for duplicate routes.
- `forge doctor` prints actionable diagnostics.
- `forge schema export` writes deterministic JSON.
- `forge migrate check` rejects a changed applied migration checksum.
- `forge extension new` generates an external extension that compiles.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-cli --test cli`

Expected: FAIL for missing commands.

- [ ] **Step 3: Implement command parsing**

Use Clap subcommands and stable exit codes:

- `0` success.

- `1` operational failure.

- `2` invalid CLI usage.

- `3` validation failure.

- `4` incompatible persisted state.

- [ ] **Step 4: Reuse production validation**

`forge check` must call the same extension preflight, system checks, migration
planner, Admin spec validator, OpenAPI validator, and route conflict validator
used by host startup.

`forge dev` starts the configured dependency manifest and process roles through
child processes; it does not bypass the normal role or readiness contracts.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-cli`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/tools/forge-cli
git commit -m "feat: expand forge platform cli"
```

### Task 2: Add Extension Testkit And Packaging

**Files:**
- Create: `crates/testing/forge-extension-testkit/Cargo.toml`
- Create: `crates/testing/forge-extension-testkit/src/lib.rs`
- Create: `crates/testing/forge-extension-testkit/src/assertions.rs`
- Create: `crates/testing/forge-extension-testkit/src/packaging.rs`
- Create: `crates/testing/forge-extension-testkit/tests/extension.rs`
- Create: `crates/tools/forge-cli/src/commands/extension_package.rs`
- Modify: `crates/tools/forge-cli/src/main.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: ExtensionManifest, Admin spec, conformance suites.
- Produces:
  - `ExtensionHarness`
  - `ExtensionHarness::manifest_valid()`
  - `ExtensionHarness::contributions_valid()`
  - `ExtensionHarness::conformance()`
  - `ExtensionPackage { manifest, checksum, artifact }`
  - `forge extension package <path>`.

- [ ] **Step 1: Write extension harness tests**

Test a valid extension, missing capability, duplicate resource, broken relation,
missing OpenAPI route, incompatible API range, and mismatched package checksum.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-extension-testkit --test extension`

Expected: FAIL.

- [ ] **Step 3: Implement the harness**

Expose focused assertions with readable diagnostics. Do not require a live
application for static extension validation.

Add a test that generates `examples/remote-extension` into a temporary directory
outside the Forge workspace and compiles it using only `forge-contracts`,
`forge-extension-api`, and `forge-kernel` dependencies.

- [ ] **Step 4: Implement packaging**

Package extension manifest, schema, migration files, checksums, license, and
documentation. Reject missing or differing checksums.
Wire `forge extension package <path>` into the CLI and use the same validation as
`forge check`.

- [ ] **Step 5: Run tests**

Run:

```bash
cargo test -p forge-extension-testkit
cargo test -p forge-cli --test cli
```

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/testing/forge-extension-testkit crates/tools/forge-cli/src/commands/extension_package.rs
git commit -m "feat: add extension testkit and packaging"
```

### Task 3: Add Remote Extension Protocol

**Files:**
- Create: `proto/forge/extension/v1/extension.proto`
- Create: `crates/extensions/forge-extension-remote/Cargo.toml`
- Create: `crates/extensions/forge-extension-remote/src/lib.rs`
- Create: `crates/extensions/forge-extension-remote/src/client.rs`
- Create: `crates/extensions/forge-extension-remote/src/capability.rs`
- Create: `crates/extensions/forge-extension-remote/src/fake_server.rs`
- Create: `crates/extensions/forge-extension-remote/tests/remote_extension.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: ExtensionManifest and capability tokens.
- Produces:
  - `RemoteExtensionClient`
  - `CapabilityToken`
  - `RemoteContributionRequest`
  - `RemoteHealth`
  - `FakeRemoteExtension`.

- [ ] **Step 1: Write remote extension tests**

Test:

- manifest compatibility.
- capability negotiation.
- mTLS or signed-token authentication.
- signed manifest checksum verification.
- replay nonce validation.

- health and shutdown.

- unauthorized capability access.

- invalid response schema.

- timeout/cancellation.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-extension-remote --test remote_extension`

Expected: FAIL.

- [ ] **Step 3: Define protocol**

Include:

- handshake.

- manifest exchange.

- capability grant.

- health.

- scoped resource/query operations.

- migrations are declared but executed by the host.

- trace propagation.

- graceful drain.

- [ ] **Step 4: Enforce isolation**

Remote extensions never receive a PostgreSQL URL or `PgPool` handle. Host-side
capability checks occur before every remote operation. Unsigned remote extensions
run only with an explicit development flag. Production requires mTLS or a
signed scoped token, a signed manifest, replay protection, and a bounded
request deadline.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-extension-remote`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml proto crates/extensions/forge-extension-remote
git commit -m "feat: add isolated remote extension protocol"
```

### Task 4: Add Security And Supply-Chain Gates

**Files:**
- Create: `docs/security/THREAT-MODEL.md`
- Create: `docs/security/SECURITY-REVIEW.md`
- Create: `deny.toml`
- Create: `scripts/security-audit.sh`
- Modify: `scripts/ci.sh`
- Modify: `.github/workflows/ci.yml`
- Modify: `deploy/Dockerfile.api`
- Modify: `deploy/nginx-spa.conf`

**Interfaces:**
- Consumes: platform contracts and deployment configuration.
- Produces: threat model, automated security gates, container and header review.

- [ ] **Step 1: Write threat-model coverage test**

Create a script/test that verifies the threat model includes:

- session invalidation.

- CSRF.

- tenant/row scope.

- field masking.

- SSRF/outbound URL policy.

- file upload and content type.

- remote extension isolation.

- Agent prompt/tool secret leakage.

- queue lease duplication.

- migration checksum.

- [ ] **Step 2: Run and verify failure**

Run: `bash scripts/security-audit.sh`

Expected: FAIL until the documented sections and gates exist.

- [ ] **Step 3: Add gates**

Run `cargo audit`, `cargo deny`, secret scanning, license checks, dependency
duplication review, container non-root check, security headers, production CORS,
and dependency feature checks.

- [ ] **Step 4: Run audit**

Run: `bash scripts/security-audit.sh`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add docs/security deny.toml scripts/security-audit.sh scripts/ci.sh .github/workflows/ci.yml deploy
git commit -m "chore: add platform security and supply-chain gates"
```

### Task 5: Add Performance, Load, And Reliability Tests

**Files:**
- Create: `crates/testing/forge-bench/Cargo.toml`
- Create: `crates/testing/forge-bench/src/lib.rs`
- Create: `crates/testing/forge-bench/benches/admin_query.rs`
- Create: `crates/testing/forge-bench/benches/jobs.rs`
- Create: `crates/testing/forge-bench/benches/agent_resume.rs`
- Create: `scripts/load-admin.sh`
- Create: `scripts/check-multi-instance.sh`
- Create: `docs/superpowers/baselines/2026-12-01-platform-performance.md`
- Modify: `scripts/ci.sh`

- [ ] **Step 1: Define baselines**

Measure:

- Admin list with 1M rows and common filters.

- export/import.

- job claim throughput.

- unique enqueue contention.

- Agent serialization/resume.

- [ ] **Step 2: Add concurrency tests**

Run multiple API/Worker/Scheduler roles and verify no duplicate scheduled fire,
no duplicate job claim, no lost outbox event, and correct session invalidation.

- [ ] **Step 3: Add thresholds**

Record thresholds in `docs/superpowers/baselines/2026-12-01-platform-performance.md`
after the first stable run. CI fails on large regressions, not machine-dependent
microbenchmarks.

- [ ] **Step 4: Run scripts**

Run:

```bash
cargo bench -p forge-bench --no-run
bash scripts/load-admin.sh --dry-run
bash scripts/check-multi-instance.sh
```

Expected: contracts compile and multi-instance checks PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/testing/forge-bench scripts docs/superpowers/baselines/2026-12-01-platform-performance.md
git commit -m "test: add performance and reliability baselines"
```

### Task 6: Publish Templates, Examples, And Migration Guides

**Files:**
- Modify: `examples/minimal-kernel`
- Modify: `examples/agent-cli`
- Modify: `examples/jobs-cli`
- Create: `examples/admin-agent/`
- Create: `examples/remote-extension/`
- Create: `templates/minimal-api/`
- Create: `templates/admin-app/`
- Create: `templates/worker-service/`
- Create: `docs/UPGRADING.md`
- Modify: `README.md`
- Modify: `docs/ARCHITECTURE.md`
- Modify: `docs/ROADMAP.md`

**Interfaces:**
- Consumes: all platform packages.
- Produces: runnable examples and migration instructions.

- [ ] **Step 1: Add example smoke tests**

Each template must compile/build and expose a scripted smoke check.
For `minimal-api`, assert `cargo tree` contains no Admin, Agent, Jobs, or
workflow runtime crate. For `worker-service`, assert no HTTP server is started.

- [ ] **Step 2: Add upgrade tests**

For Agent run format, Admin schema, and extension manifest, include a previous-format
fixture and verify accepted migration or explicit rejection.

- [ ] **Step 3: Rewrite architecture docs**

Describe contracts, runtimes, adapters, products, extensions, frontend SDK, process
roles, and external workflow/observability boundaries.

- [ ] **Step 4: Run examples**

Run:

```bash
bash scripts/smoke-admin-platform.sh
bash scripts/smoke-examples.sh
```

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add examples templates docs README.md
git commit -m "docs: publish forge platform templates and upgrade guide"
```

### Task 7: Define Supported Versions And Release Gates

**Files:**
- Create: `docs/SUPPORTED-VERSIONS.md`
- Create: `docs/RELEASE.md`
- Create: `scripts/check-supported-versions.sh`
- Modify: `Cargo.toml`
- Modify: `package.json`
- Modify: `.github/workflows/ci.yml`

- [ ] **Step 1: Define the support matrix**

Include:

- Rust version.

- PostgreSQL version.

- Redis version.

- Node/pnpm versions.

- browsers.

- optional Temporal/Langfuse versions.

- [ ] **Step 2: Add CI matrix**

Exercise the minimum and current Rust/PostgreSQL versions, frontend package
manager version, and browser targets.

- [ ] **Step 3: Add release checklist**

Verify:

- migration immutability.

- schema checksum.

- Agent run compatibility.

- extension API range.

- security gates.

- signed artifacts.

- changelog and upgrade notes.

- [ ] **Step 4: Run support checks**

Run: `bash scripts/check-supported-versions.sh`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add docs/SUPPORTED-VERSIONS.md docs/RELEASE.md scripts/check-supported-versions.sh Cargo.toml package.json .github/workflows/ci.yml
git commit -m "chore: define supported versions and release gates"
```

### Task 8: Add S3-Compatible Object Storage

**Files:**
- Create: `crates/runtime/forge-storage/Cargo.toml`
- Create: `crates/runtime/forge-storage/src/lib.rs`
- Create: `crates/runtime/forge-storage/src/object.rs`
- Create: `crates/runtime/forge-storage/src/signed_url.rs`
- Create: `crates/runtime/forge-storage/tests/object.rs`
- Create: `crates/adapters/forge-storage-s3/Cargo.toml`
- Create: `crates/adapters/forge-storage-s3/src/lib.rs`
- Create: `crates/adapters/forge-storage-s3/tests/s3.rs`
- Modify: `crates/capabilities/forge-admin-storage/src/store.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: actor/scope/authorization, file metadata.
- Produces:
  - `ObjectStore`
  - `ObjectMetadata`
  - `SignedUpload`
  - `SignedDownload`
  - `S3ObjectStore`.

- [ ] **Step 1: Write object-store tests**

Test:

- metadata and bytes are separate.
- signed URL expiry and content type.
- key generation is non-user-controlled.
- upload size and extension policy are enforced.
- authorization is checked when a signed URL is issued; sensitive downloads
  use the Forge proxy when per-request recheck or revocation is required.
- storage failures do not leave metadata without bytes.

- [ ] **Step 2: Run and verify failure**

Run: `cargo test -p forge-storage --test object`

Run: `cargo test -p forge-storage-s3 --test s3`

Expected: FAIL.

- [ ] **Step 3: Implement the storage contract**

Support local and object-store adapters with the same API. Include a virus-scan
adapter boundary, but do not bundle a scanner.

- [ ] **Step 4: Implement S3-compatible storage**

Use an established S3 client. Do not implement request signing manually.

- [ ] **Step 5: Run tests**

Run the focused tests with the fake/local object store; mark external S3 tests
ignored.

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/runtime/forge-storage crates/adapters/forge-storage-s3 crates/capabilities/forge-admin-storage/src/store.rs
git commit -m "feat: add s3-compatible object storage"
```

### Task 9: Execute Foundation Acceptance

**Files:**
- Create: `docs/superpowers/baselines/2026-12-01-platform-acceptance.md`
- Modify: `scripts/ci.sh`
- Create: `scripts/e2e-platform-foundation.sh`

- [ ] **Step 1: Cover all 23 spec acceptance criteria**

Record command, artifact, or test for every item in the design spec's
`Acceptance Criteria` section. Do not mark an item complete without executable
evidence.

- [ ] **Step 2: Run full CI**

Run: `bash scripts/ci.sh`

Expected: PASS.

- [ ] **Step 3: Run role and end-to-end acceptance**

Run:

```bash
bash scripts/e2e-platform-foundation.sh
bash scripts/check-multi-instance.sh
```

Expected: PASS.

- [ ] **Step 4: Review unresolved risks**

Update the risk table with evidence and accepted residuals. Any high-severity
unresolved risk blocks a stable release.

- [ ] **Step 5: Commit**

```bash
git add docs/superpowers/baselines/2026-12-01-platform-acceptance.md scripts/ci.sh scripts/e2e-platform-foundation.sh
git commit -m "chore: record forge platform foundation acceptance"
```




