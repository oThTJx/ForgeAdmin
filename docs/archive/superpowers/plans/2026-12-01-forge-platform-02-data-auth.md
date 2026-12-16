> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Platform 02: Data, Query, and Authorization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace flat data queries and boolean authorization with typed query plans, transactional unit-of-work support, obligation-based decisions, and production authentication adapters.

**Architecture:** Extend `forge-data` with a query/obligation-neutral query plan and unit-of-work contract. Extend `forge-auth` and `forge-kernel` with explainable decisions and authoritative invalidation, then add OIDC and MFA/API-key adapters without coupling them to Admin.

**Tech Stack:** Rust 1.85+, SQLx/PostgreSQL, Axum-independent contracts, serde, JSON Schema, Argon2, OIDC/JWT validation, TOTP, Redis/Postgres stores.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- Missing or undeclared record scope and field permissions fail closed.
- A hidden field is removed from reads, writes, filters, sorts, exports, metadata, and audit projection.
- Query values are parsed by field type before reaching SQL.
- Mandatory business write, audit, idempotency completion, and outbox records commit atomically.
- User disablement and permission changes invalidate affected sessions authoritatively.
- External identity and MFA adapters remain optional features.
- Forge Admin must build and run after every task.

## Review Focus

- A restricted user filters on a hidden field and the server returns no information about its values.
- A filter uses a valid field name with an invalid operator for its type and receives a typed validation error.
- A write commits but mandatory audit insertion fails; neither the write nor idempotency completion may remain committed.
- A disabled user retries with an existing Redis session and is rejected immediately.
- An OIDC callback with mismatched state, nonce, issuer, audience, or PKCE verifier is rejected.

---

### Task 1: Add QueryPlan And FilterExpr

**Files:**
- Create: `crates/contracts/forge-contracts/src/data/error.rs`
- Create: `crates/contracts/forge-contracts/src/data/executor.rs`
- Create: `crates/contracts/forge-contracts/src/data/value.rs`
- Create: `crates/contracts/forge-contracts/src/data/filter.rs`
- Create: `crates/contracts/forge-contracts/src/data/query_plan.rs`
- Modify: `crates/contracts/forge-contracts/src/data/mod.rs`
- Modify: `crates/runtime/forge-data/src/error.rs`
- Modify: `crates/runtime/forge-data/src/executor.rs`
- Modify: `crates/runtime/forge-data/src/value.rs`
- Modify: `crates/runtime/forge-data/src/query.rs`
- Modify: `crates/runtime/forge-data/src/lib.rs`
- Modify: `crates/runtime/forge-data/Cargo.toml`
- Create: `crates/contracts/forge-contracts/tests/query_plan.rs`

**Interfaces:**
- Consumes: `forge_data::Value`.
- Produces:
  - `FilterExpr`
  - `FilterOperator`
  - `Pagination { Offset { start, limit }, Cursor { after: Option<String>, limit } }`
  - `Projection { Fields(Vec<String>), All }`
  - `QueryPlan`
  - Stable `DataError`, `Statement`, `Row`, `Value`, `Executor`, and
    `Transaction` contracts in `forge-contracts::data`.
  - `forge_data::compile_query_plan(table: &str, plan: &QueryPlan) -> DataResult<SelectQuery>`

- [x] **Step 1: Write filter compilation tests**

```rust
#[test]
fn range_and_set_filters_compile_to_parameters() {
    let plan = QueryPlan::new("orders")
        .filter(FilterExpr::compare("qty", FilterOperator::Gte, Value::I64(2)))
        .filter(FilterExpr::is_in(
            "status",
            vec![Value::String("open".into()), Value::String("paid".into())],
        ));
    let query = forge_data::compile_query_plan("orders", &plan).expect("compile");
    assert!(query.compile().sql.contains("qty >= $1"));
    assert!(query.compile().sql.contains("status IN ($2, $3)"));
}

#[test]
fn empty_or_is_always_false() {
    let plan = QueryPlan::new("orders").filter(FilterExpr::Or(vec![]));
    let sql = forge_data::compile_query_plan("orders", &plan).unwrap().compile().sql;
    assert!(sql.contains("1 = 0"));
}
```

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-contracts --test query_plan`

Expected: FAIL because filter/query-plan types do not exist.

- [x] **Step 3: Implement the typed AST**

Support operators:

```text
Eq, Ne, Gt, Gte, Lt, Lte
In, NotIn
IsNull, IsNotNull
StartsWith, EndsWith, Contains
Between
DateRange
And, Or, Not
```

Do not add field-resolution or authorization to `forge-data`; it remains a
secure compiled plan supplied by Admin/Auth. Move driver-neutral Statement,
Value, Row, Executor, Transaction, error, filter, and query DTOs to
`forge-contracts::data`; `forge-data` re-exports them and supplies memory/runtime
helpers and query compilation.

- [x] **Step 4: Extend `Condition` compilation**

Add the missing SQL forms for `IN`, `NOT IN`, null checks, prefix/suffix
contains, between, and date ranges. Escape LIKE metacharacters consistently.

- [x] **Step 5: Run tests**

Run: `cargo test -p forge-data`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/runtime/forge-data
git commit -m "feat: add typed data query plans"
```

### Task 2: Parse Refine-Style Nested Filters

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/query_params.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/refine_query.rs`

**Interfaces:**
- Consumes: `FilterExpr`, `FilterOperator`, `Pagination`.
- Produces:
  - `UnsecuredQueryRequest`
  - `parse_refine_query(resource_id: &str, params: &BTreeMap<String, String>) -> Result<UnsecuredQueryRequest, QueryParseError>`
  - `QueryParseError { UnknownOperator, InvalidIndex, InvalidValue, ConflictingPagination }`

- [x] **Step 1: Write query parsing tests**

```rust
#[test]
fn parses_refine_filter_array() {
    let params = params([
        ("filters[0][field]", "qty"),
        ("filters[0][operator]", "gte"),
        ("filters[0][value]", "3"),
        ("sorters[0][field]", "created_at"),
        ("sorters[0][order]", "desc"),
        ("pagination[page]", "2"),
        ("pagination[pageSize]", "25"),
    ]);
    let query = parse_refine_query("orders", &params).expect("parse");
    assert_eq!(query.filters.len(), 1);
    assert_eq!(query.sorts[0].field, "created_at");
    assert_eq!(query.offset(), 25);
    assert_eq!(query.limit(), 25);
}

#[test]
fn unknown_operator_is_an_error() {
    let params = params([
        ("filters[0][field]", "qty"),
        ("filters[0][operator]", "sql"),
        ("filters[0][value]", "anything"),
    ]);
    assert!(matches!(
        parse_refine_query("orders", &params),
        Err(QueryParseError::UnknownOperator(_))
    ));
}
```

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test refine_query`

Expected: FAIL.

- [x] **Step 3: Implement parsing**

Support:

- Nested `filters[i][field|operator|value]`.
- Nested `sorters[i][field|order]`.
- `pagination[page|pageSize]`.
- `meta` values defined by the typed Admin schema.

Reject malformed indexes, conflicting pagination modes, unknown query keys, and
any alternative query dialect. The parser has one canonical input contract.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-admin-runtime --test refine_query`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime/src crates/runtime/forge-admin-runtime/tests/refine_query.rs
git commit -m "feat: parse refine admin query contract"
```

### Task 3: Secure And Execute Query Plans

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/resource.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/policy.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/sql.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/query_operators.rs`

**Interfaces:**
- Consumes: `UnsecuredQueryRequest`, `QueryPlan`, `AdminPolicy`.
- Produces:
  - `SecuredQuery::plan() -> &QueryPlan`
  - `secure_query(..., request: UnsecuredQueryRequest) -> AdminResult<SecuredQuery>`
  - providers execute the secured plan without reinterpreting untrusted strings.

- [x] **Step 1: Write security/operator tests**

Test:

- `gte` and `in` work on declared fields.
- hidden field filter is rejected with `field_denied`.
- undeclared operator returns a bad request.
- sort on hidden field is rejected.
- row scope is attached to every aggregate and list query.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test query_operators`

Expected: FAIL.

- [x] **Step 3: Implement field-type-aware coercion**

Create `FieldValueParser` in Admin runtime. Parse integer, float, boolean,
string, timestamp, date, and JSON values from query strings. Operators not
supported by a field kind return `QueryParseError`.

- [x] **Step 4: Add row/field obligations to query compilation**

Compile the policy scope into the top-level AND condition. Reject unauthorized
field filters instead of silently dropping them when the client explicitly
names a field.

- [x] **Step 5: Update providers**

Update memory and table providers to execute `QueryPlan`; the PostgreSQL table
provider must use one query shape for data and count so the same scope applies.

- [x] **Step 6: Run tests**

Run:

```bash
cargo test -p forge-admin-runtime --test query_operators
cargo test -p forge-admin-runtime --test sql_safety
cargo test -p forge-admin-runtime --test list_query
```

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/runtime/forge-admin-runtime
git commit -m "feat: secure typed admin queries"
```

### Task 4: Add Transactional UnitOfWork

**Files:**
- Create: `crates/contracts/forge-contracts/src/data/outbox.rs`
- Modify: `crates/contracts/forge-contracts/src/data/mod.rs`
- Create: `crates/runtime/forge-data/src/uow.rs`
- Modify: `crates/runtime/forge-data/src/lib.rs`
- Modify: `crates/adapters/forge-data-postgres/src/pool.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/audit.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/pg_audit.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/resource.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Create: `crates/runtime/forge-data/tests/uow.rs`
- Create: `crates/adapters/forge-data-postgres/tests/pg_uow.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/transactional_crud.rs`

**Interfaces:**
- Consumes: existing `Transaction`.
- Produces:
  - `UnitOfWork`
  - `UowFuture<'a, T>`
  - `UnitOfWork::transaction<'a, T>(&'a self, work: impl FnOnce(&'a dyn Transaction) -> UowFuture<'a, T> + Send + 'a) -> DataResult<T>`
  - `AuditSink::append_in(&dyn Transaction, AuditEntry) -> AuditResult<()>`
  - `ResourceDataProvider::{create_in, update_in, delete_in}`
  - `OutboxAppender::append_in(&dyn Transaction, PendingEvent)`
  - `AdminRuntime::with_unit_of_work(...)`.

- [x] **Step 1: Write atomicity tests**

Memory test: insert a row, append audit, return error after audit; commit must
not occur.

PostgreSQL ignored integration test: force audit statement failure and assert
the business row is absent.

- [x] **Step 2: Run and verify failure**

Run:

```bash
cargo test -p forge-data --test uow
cargo test -p forge-data-postgres --test pg_uow
```

Expected: FAIL.

- [x] **Step 3: Implement the transaction helper**

Commit only when the closure returns `Ok`; always rollback on `Err` or panic by
dropping the transaction. Do not expose a committed transaction.

- [x] **Step 4: Add transactional audit**

Add `append_in` to `AuditSink`; implement it for memory and PostgreSQL.

- [x] **Step 5: Connect generated CRUD to UnitOfWork**

Add transaction-aware provider mutations and make `AdminRuntime` run generated
create/update/delete plus mandatory audit, idempotency completion, and outbox
insertion inside one transaction. Memory providers implement the same
transaction-aware contract for tests, but production providers must not fall
back to non-transactional audit. Add a `RecordingOutbox` test double; Plan 05
supplies the production PostgreSQL outbox implementation.

- [x] **Step 6: Run tests**

Run the focused tests and, when `FORGE_DATABASE_URL` is present,
`cargo test -p forge-data-postgres --test pg_uow -- --ignored`. Also run
`cargo test -p forge-admin-runtime --test transactional_crud`.

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/runtime/forge-data crates/adapters/forge-data-postgres crates/runtime/forge-admin-runtime/src
git commit -m "feat: add transactional unit of work"
```

### Task 5: Canonicalize Migration Ledger And Integrity Checks

**Files:**
- Modify: `crates/runtime/forge-data/src/migration.rs`
- Modify: `crates/adapters/forge-data-postgres/src/migration.rs`
- Modify: `crates/runtime/forge-data/tests/migration_runner.rs`
- Create: `crates/adapters/forge-data-postgres/tests/pg_migration_checksum.rs`
- Create: `crates/runtime/forge-data/tests/migration_checksum.rs`
- Create: `crates/adapters/forge-data-postgres/src/migration_ledger_cutover.sql`
- Create: `crates/adapters/forge-data-postgres/tests/fixtures/pre-cutover-ledgers.sql`

**Interfaces:**
- Consumes: immutable `Migration` manifests and stable host, module, and extension
  identities.
- Produces:
  - `MigrationOwnerKind { Host, Module, Extension }`
  - `MigrationOwner { kind: MigrationOwnerKind, id: String }`
  - `MigrationIdentity { owner: MigrationOwner, version: i64 }`
  - `MigrationChecksum([u8; 32])`
  - `AppliedMigration { identity, host_version, name, checksum, applied_at, duration }`
  - `MigrationAttempt { identity, host_version, started_at, finished_at, outcome, error_summary }`
  - `MigrationStore::applied_registry()`
  - `Migrator::check(&store)` separate from `Migrator::up(&store)`.

- [x] **Step 1: Write checksum tests**

Assert:

- a migration record stores the SHA-256 of immutable SQL and name.
- the same version may exist under different owners, while a duplicate identity
  fails.
- unchanged SQL passes `check`.
- changed SQL for an applied version returns `ChecksumMismatch`.
- a successful or failed attempt is recorded without becoming an applied
  migration.
- the pre-cutover fixture converts all rows once and leaves exactly the canonical
  ledger tables.
- unresolved missing checksums fail verification; there is no runtime automatic
  backfill.

- [x] **Step 2: Run and verify failure**

Run:

```bash
cargo test -p forge-data --test migration_checksum
cargo test -p forge-data-postgres --test pg_migration_checksum
```

Expected: FAIL.

- [x] **Step 3: Extend the migration contract**

Create one canonical `forge_schema_migrations` table with primary key
`(owner_kind, owner_id, version)` and one append-only
`forge_schema_migration_attempts` table for successful and failed execution
history. Compute checksums when planning migrations. Persist owner identity, host
version, name, checksum, applied time, and duration. Never update an applied
checksum automatically.

- [x] **Step 4: Perform the one-time ledger cutover**

Implement `migration_ledger_cutover.sql` as an immutable bootstrap migration:

- Match and convert host rows to owner `forge.host.forge-admin`.
- Map `forge.plugin.system`, `forge.plugin.task`, and `forge.plugin.storage` to
  the corresponding `forge.module.*` owners.
- Map `forge.plugin.orders` and `forge.plugin.crm` to the corresponding
  `forge.extension.*` owners.
- Read both pre-cutover PostgreSQL ledger tables, backfill checksums only from
  the immutable migration catalog, fail on ambiguous identity, verify every row,
  and drop the source tables in the same transaction.
- Remove all runtime references to the source tables. No alias view, fallback
  read, dual write, or persistent owner-metadata column is allowed.

- [x] **Step 5: Add `check` to the migrator**

`check` runs without applying SQL. Production verify-only startup and
`forge migrate check` use this path.

- [x] **Step 6: Run tests**

Run the focused tests and the ignored PostgreSQL test when a database URL is
available.

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/runtime/forge-data crates/adapters/forge-data-postgres
git commit -m "refactor: canonicalize migration ownership and checksums"
```

### Task 6: Replace Boolean Authorization With Explainable Obligations

**Files:**
- Modify: `crates/kernel/forge-kernel/src/core/authz.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/policy.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/audit.rs`
- Create: `crates/runtime/forge-admin-runtime/tests/authorization_obligations.rs`

**Interfaces:**
- Consumes: principal identity and resource scope.
- Produces:
  - `DecisionEffect { Allow, Deny }`
  - `AuthorizationDecision { effect, reason_code, safe_message, obligations }`
  - `PolicyObligation { RowConstraint, FieldMask, RequireAudit, RequireIdempotency }`
  - `AuthorizationDecision::allow()`
  - `AuthorizationDecision::deny(reason_code)`
  - `AuthorizationDecision::with_obligation(...)`

- [x] **Step 1: Write decision tests**

Assert:

- undeclared action returns deny with `action_undeclared`.
- dept scope without subtree returns deny or a never-true row constraint.
- field denial includes the hidden field in `FieldMask`.
- mandatory audit resources include `RequireAudit`.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-admin-runtime --test authorization_obligations`

Expected: FAIL.

- [x] **Step 3: Implement the decision type**

Keep `reason_code` stable and machine-readable. Keep `safe_message` optional and
localizable; do not expose internal rule names unless explicitly safe.

- [x] **Step 4: Apply obligations at every boundary**

Project list/detail/export/audit/meta responses, validate write field masks, and
require audit/idempotency where declared.

- [x] **Step 5: Run regression tests**

Run:

```bash
cargo test -p forge-admin-runtime --test p0_security
cargo test -p forge-admin-runtime --test authorization_obligations
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/kernel/forge-kernel/src/core/authz.rs crates/runtime/forge-admin-runtime
git commit -m "feat: return explicit authorization obligations"
```

### Task 7: Make Session And Permission Invalidation Authoritative

**Files:**
- Modify: `crates/runtime/forge-auth/src/service.rs`
- Modify: `crates/runtime/forge-auth/src/session.rs`
- Modify: `crates/runtime/forge-auth/src/postgres.rs`
- Modify: `crates/runtime/forge-auth/src/redis.rs`
- Modify: `crates/capabilities/forge-module-system/src/routes/users.rs`
- Modify: `crates/capabilities/forge-module-system/src/routes/system.rs`
- Create: `crates/runtime/forge-auth/tests/authoritative_invalidation.rs`

**Interfaces:**
- Consumes: `SessionInvalidation`.
- Produces:
  - `PrincipalState { user_id, active, perm_version, entry_allowlist }`
  - `SessionValidator::validate_principal(&PrincipalState) -> AuthResult<()>`
  - `SessionInvalidation::revoke_user_sessions`
  - `SessionInvalidation::bump_perm_version`

- [x] **Step 1: Write invalidation tests**

Test:

- user disabled after login cannot use the old session.
- role/menu/permission change increments `perm_version`.
- entry allow-list change revokes sessions.
- password reset revokes all sessions except the active reset flow when policy
  allows it.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-auth --test authoritative_invalidation`

Expected: FAIL where behavior is not enforced.

- [x] **Step 3: Validate current user state per request**

The session cache may provide fast principal data, but authorization must
verify active state and `perm_version` against the authoritative directory/store.

- [x] **Step 4: Connect mutation paths**

User disable/delete, role permission update, entry update, password reset, and
security-group changes call invalidation before returning success.

- [x] **Step 5: Run tests**

Run:

```bash
cargo test -p forge-auth
cargo test -p forge-module-system
```

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/runtime/forge-auth crates/capabilities/forge-module-system/src/routes
git commit -m "fix: make session invalidation authoritative"
```

### Task 8: Add API Keys

**Files:**
- Create: `crates/runtime/forge-auth/src/api_key.rs`
- Create: `crates/runtime/forge-auth/tests/api_key.rs`
- Modify: `crates/runtime/forge-auth/src/lib.rs`

**Interfaces:**
- Consumes: identity and session contracts.
- Produces:
  - `ApiKeyAuthenticator`
  - `ApiKeyMetadata { id, actor, scopes, expires_at, last_used_at }`
  - `ApiKeyAuthenticator::issue`, `authenticate`, `revoke`.

- [x] **Step 1: Write API-key tests**

Assert only a keyed hash is stored, expired keys fail, revocation is immediate,
scope is enforced, and last-used updates do not reveal the secret.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-auth --test api_key`

Expected: FAIL.

- [x] **Step 3: Implement API keys**

Use an opaque public prefix plus secret. Store a keyed hash and metadata.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-auth --test api_key`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-auth
git commit -m "feat: add secure api keys"
```

### Task 9: Add OIDC Authorization Code With PKCE

**Files:**
- Create: `crates/adapters/forge-auth-oidc/Cargo.toml`
- Create: `crates/adapters/forge-auth-oidc/src/lib.rs`
- Create: `crates/adapters/forge-auth-oidc/src/authorize.rs`
- Create: `crates/adapters/forge-auth-oidc/src/callback.rs`
- Create: `crates/adapters/forge-auth-oidc/tests/oidc.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: identity and session contracts.
- Produces:
  - `OidcProviderConfig`
  - `OidcFlow::authorization_url()`
  - `OidcFlow::exchange_code()`.

- [x] **Step 1: Write OIDC tests**

Use local test keys and reject bad state, nonce, issuer, audience, expiry, and
PKCE verifier.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-auth-oidc --test oidc`

Expected: FAIL.

- [x] **Step 3: Implement OIDC**

Validate state, nonce, issuer, audience, signature, expiry, and PKCE. Map
configurable claims to Forge identities and entries.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-auth-oidc --test oidc`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/adapters/forge-auth-oidc
git commit -m "feat: add oidc authorization code flow"
```

### Task 10: Add TOTP MFA

**Files:**
- Create: `crates/runtime/forge-auth/src/totp.rs`
- Create: `crates/runtime/forge-auth/tests/totp.rs`
- Modify: `crates/runtime/forge-auth/Cargo.toml`

**Interfaces:**
- Consumes: `SecretCipher`.
- Produces:
  - `TotpSecret`
  - `TotpVerifier`
  - `TotpVerifier::enroll`, `verify`.

- [x] **Step 1: Write TOTP tests**

Assert clock-skew acceptance, last-time-step replay rejection, secret
encryption, and recovery-code single use.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-auth --test totp`

Expected: FAIL.

- [x] **Step 3: Implement TOTP**

Use a vetted TOTP implementation. Encrypt secrets through `SecretCipher`.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-auth --test totp`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-auth
git commit -m "feat: add totp mfa"
```

### Task 11: Add WebAuthn

**Files:**
- Create: `crates/runtime/forge-auth/src/webauthn.rs`
- Create: `crates/runtime/forge-auth/tests/webauthn.rs`
- Modify: `crates/runtime/forge-auth/Cargo.toml`

**Interfaces:**
- Consumes: challenge/session and secret contracts.
- Produces:
  - `WebAuthnCredential`
  - `WebAuthnRegistration`
  - `WebAuthnAssertion`.

- [x] **Step 1: Write WebAuthn tests**

Assert challenge is single-use and origin-bound, credential counter regression
is rejected, and revoked credentials fail authentication.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-auth --test webauthn`

Expected: FAIL.

- [x] **Step 3: Implement WebAuthn**

Use a vetted WebAuthn implementation and store only public credential material.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-auth --test webauthn`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-auth
git commit -m "feat: add webauthn authentication"
```

### Task 12: Add Invitations

**Files:**
- Create: `crates/runtime/forge-auth/src/invitation.rs`
- Create: `crates/runtime/forge-auth/tests/invitation.rs`

**Interfaces:**
- Consumes: identity/session contracts.
- Produces:
  - `InvitationToken`
  - `InvitationService::issue`, `accept`, `revoke`.

- [x] **Step 1: Write invitation tests**

Assert expiration, single use, target identity binding, and revocation.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-auth --test invitation`

Expected: FAIL.

- [x] **Step 3: Implement invitations**

Bind each token to one intended identity/email and store only its hash.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-auth --test invitation`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-auth
git commit -m "feat: add invitation lifecycle"
```

### Task 13: Add Optional SAML

**Files:**
- Create: `crates/adapters/forge-auth-saml/Cargo.toml`
- Create: `crates/adapters/forge-auth-saml/src/lib.rs`
- Create: `crates/adapters/forge-auth-saml/tests/saml.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: identity/session contract and typed configuration.
- Produces:
  - `SamlIdentityProvider`
  - `SamlAssertionValidator`.

- [x] **Step 1: Write SAML tests**

Assert signature, issuer, audience, expiry, and replay ID validation; reject
unsigned assertions.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-auth-saml --test saml`

Expected: FAIL.

- [x] **Step 3: Implement SAML**

Use a vetted XML-security implementation. Never parse unsigned assertions as
trusted.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-auth-saml --test saml`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/adapters/forge-auth-saml
git commit -m "feat: add optional saml identity adapter"
```

### Task 14: Data/Auth Milestone Verification

**Files:**
- Modify: `docs/STABILITY.md`
- Modify: `CHANGELOG.md`
- Modify: `scripts/ci.sh`

**Interfaces:**
- Consumes: Tasks 1-13.
- Produces: documented stable/beta auth and data contracts.

- [x] **Step 1: Document contract levels**

Mark query plan and authorization decisions Stable; API keys and TOTP Beta;
OIDC Stable after conformance passes.

- [x] **Step 2: Add conformance commands to CI**

Add focused tests for query operators, invalidation, OIDC, API keys, MFA, and
PostgreSQL UnitOfWork.

- [x] **Step 3: Run milestone checks**

Run:

```bash
cargo test -p forge-data -p forge-auth -p forge-admin-runtime -p forge-auth-oidc
cargo check -p forge-admin-server
powershell -File scripts/check-dep-edges.ps1
```

Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add docs/STABILITY.md CHANGELOG.md scripts/ci.sh
git commit -m "docs: publish data and auth contract maturity"
```

