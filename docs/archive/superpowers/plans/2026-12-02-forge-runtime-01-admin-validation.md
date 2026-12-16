> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Admin Validation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Enforce every declared `FieldSpec` constraint before persistence and return stable field-level validation errors.

**Architecture:** Keep `FieldSpec` as the stable source of truth. Reject invalid declarations in `forge-contracts`, compile a runtime validator in `forge-admin-runtime`, and map failures to an additive web error envelope before any transaction starts.

**Tech Stack:** Rust 1.85, serde_json, regex, uuid, time/date parsing, thiserror, forge-web.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- `forge-contracts` remains I/O-free.
- Validation runs before a unit of work or provider write.
- PATCH validates supplied fields; PUT validates the resulting writable record.
- Existing `error`, `code`, and `message` envelope fields remain unchanged.
- Internal regex/configuration failures are not returned as client errors.
- Import and bulk operations use the same create/update validation path.

## Review Focus

- An invalid regex is accepted at registration and fails on the first request.
- A non-nullable field is omitted from PUT and still commits as `null`.
- A validation failure opens a Postgres transaction or consumes an outbox/idempotency key.
- A string length counts bytes rather than Unicode scalar values.
- An unknown/read-only field is reported as a type error instead of a forbidden write.

Each focus has a named assertion in Tasks 1-6.

---

### Task 1: Validate Field Constraint Declarations

**Files:**
- Modify: `crates/contracts/forge-contracts/Cargo.toml`
- Modify: `crates/contracts/forge-contracts/src/admin/validation.rs`
- Modify: `crates/contracts/forge-contracts/src/admin/spec.rs`
- Modify: `crates/contracts/forge-contracts/src/admin/field.rs`
- Modify: `crates/contracts/forge-contracts/src/web/mod.rs`
- Test: `crates/contracts/forge-contracts/tests/admin_spec.rs`

**Interfaces:**
- Consumes: `FieldSpec`, `FieldKind`, `FieldValidation`.
- Produces: `AdminSpecError` variants `InvalidLengthRange(String)`,
  `InvalidNumericRange(String)`, `InvalidPattern(String)`, `EnumValuesRequired(String)`,
  `ValidationKindMismatch(String)`, a serializable `ValidationIssue`, and
  `FieldSpec::with_validation(self, FieldValidation) -> FieldSpec`.

- [x] **Step 1: Write failing declaration tests**

Add tests asserting:

```rust
assert_eq!(
    FieldSpec::text("name")
        .with_validation(FieldValidation {
            min_length: Some(10),
            max_length: Some(2),
            ..Default::default()
        })
        .validate_definition("name")
        .unwrap_err(),
    AdminSpecError::InvalidLengthRange("name".into())
);
```

Also cover `min > max`, an invalid `(`, `enum` with no values, `pattern` on `int`, and a `null`
default on a non-nullable field.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-contracts --test admin_spec`

Expected: FAIL because the new errors and `FieldSpec::validate_definition` do not exist.

- [x] **Step 3: Implement declaration validation**

Add `FieldSpec::validate_definition(&self, field: &str) -> AdminSpecResult<()>` and call it
inside `AdminResourceSpec::validate`. Compile `pattern` once during this validation with
`regex::Regex::new`; return `InvalidPattern` on failure.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-contracts --test admin_spec`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/contracts/forge-contracts/Cargo.toml crates/contracts/forge-contracts/src/admin/validation.rs crates/contracts/forge-contracts/src/admin/spec.rs crates/contracts/forge-contracts/src/admin/field.rs crates/contracts/forge-contracts/src/web/mod.rs crates/contracts/forge-contracts/tests/admin_spec.rs Cargo.lock
git commit -m "feat: validate admin field declarations"
```

### Task 2: Implement Kind And Constraint Validation

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/field_validation.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`
- Modify: `crates/runtime/forge-admin-runtime/Cargo.toml`
- Test: `crates/runtime/forge-admin-runtime/tests/field_validation.rs`

**Interfaces:**
- Consumes: `forge_contracts::admin::{FieldSpec, FieldKind}`.
- Produces:

```rust
pub struct CompiledFieldValidator {
    pub field: String,
    /* regex and parsed constraints */
}

impl CompiledFieldValidator {
    pub fn compile(field: &FieldSpec) -> Result<Self, AdminError>;
    pub fn validate(&self, value: &serde_json::Value)
        -> Result<(), Vec<forge_contracts::web::ValidationIssue>>;
}
```

- [x] **Step 1: Write failing validator tests**

Use table-driven tests for all ten field kinds and exact issue codes:

```rust
assert_issue(
    FieldSpec::text("name").required(),
    serde_json::Value::Null,
    "required",
);
assert_issue(text_max(3), json!("你好世界"), "max_length");
assert_issue(FieldSpec::int("qty"), json!(2.5), "type");
assert_issue(enum_field(vec!["open", "closed"]), json!("other"), "enum");
```

Cover `pattern`, `min`, `max`, UUID, `YYYY-MM-DD`, RFC 3339 timestamp, integer Unix timestamp,
decimal string, finite float, and `json` accepting every JSON kind.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-admin-runtime --test field_validation`

Expected: FAIL because `CompiledFieldValidator` does not exist.

- [x] **Step 3: Implement the compiler and validator**

Compile patterns once. Count text lengths with `chars().count()`. Validate regex with
`is_match` without implicit anchoring. Return at most one issue per field, choosing the first
deterministic constraint in the order required, type, length, range, pattern, enum.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-admin-runtime --test field_validation`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime/src/field_validation.rs crates/runtime/forge-admin-runtime/src/lib.rs crates/runtime/forge-admin-runtime/Cargo.toml crates/runtime/forge-admin-runtime/tests/field_validation.rs Cargo.lock
git commit -m "feat: add admin field validator"
```

### Task 3: Integrate Create, Update, Defaults, And Registration

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/validation.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/action.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/spec_field_enforcement.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/put_semantics.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/xlsx_roundtrip.rs`

**Interfaces:**
- Consumes: `CompiledFieldValidator::validate` and existing mass-assignment validation.
- Produces:

```rust
fn validate_create_record(
    spec: &AdminResourceSpec,
    validators: &BTreeMap<String, CompiledFieldValidator>,
    principal: &AdminPrincipal,
    data: &serde_json::Value,
) -> AdminResult<serde_json::Value>;

fn validate_update_record(
    spec: &AdminResourceSpec,
    validators: &BTreeMap<String, CompiledFieldValidator>,
    principal: &AdminPrincipal,
    before: &serde_json::Value,
    patch: &serde_json::Value,
    put: bool,
) -> AdminResult<serde_json::Value>;
```

- [x] **Step 1: Write failing integration tests**

Assert:

- create applies a declared default before validation
- create rejects a missing required field
- PATCH preserves a required field that is absent
- PATCH rejects explicit `null` for non-nullable
- PUT rejects an omitted required writable field after replacement
- XLSX import rejects the same invalid value
- an invalid value never calls the provider

- [x] **Step 2: Run tests to verify failure**

Run:

```powershell
cargo test -p forge-admin-runtime --test spec_field_enforcement
cargo test -p forge-admin-runtime --test put_semantics
cargo test -p forge-admin-runtime --test xlsx_roundtrip
```

Expected: FAIL on the new required/type/default assertions.

- [x] **Step 3: Integrate validation before persistence**

At registration, compile one validator per field and fail registration on configuration error.
In create/update/action/import paths, run mass-assignment validation first, then field
validation, and only then open a unit of work or call the provider.

- [x] **Step 4: Run tests to verify pass**

Re-run the three commands from Step 2.

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime/src/provider.rs crates/runtime/forge-admin-runtime/src/validation.rs crates/runtime/forge-admin-runtime/src/action.rs crates/runtime/forge-admin-runtime/tests/spec_field_enforcement.rs crates/runtime/forge-admin-runtime/tests/put_semantics.rs crates/runtime/forge-admin-runtime/tests/xlsx_roundtrip.rs
git commit -m "feat: enforce admin field validation"
```

### Task 4: Add Structured Validation Errors

**Files:**
- Modify: `crates/contracts/forge-contracts/src/admin/validation.rs`
- Modify: `crates/runtime/forge-web/src/error.rs`
- Modify: `crates/runtime/forge-web/src/response.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/error.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/http.rs`
- Test: `crates/runtime/forge-web/tests/validate_json.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/spec_field_enforcement.rs`

**Interfaces:**
- Produces:

```rust
pub enum AdminError {
    Validation(Vec<ValidationIssue>),
    // existing variants
}

pub enum WebError {
    Validation(Vec<ValidationIssue>),
    // existing variants
}
```

- [x] **Step 1: Write failing envelope tests**

Assert status `400`, `code == "validation_failed"`, and:

```json
{
  "error": "validation failed",
  "code": "validation_failed",
  "message": "validation failed",
  "details": {
    "validation": [
      {"field": "title", "code": "required", "message": "must not be null"}
    ]
  }
}
```

Also assert 401/403/500 envelopes contain no `details.validation`.

- [x] **Step 2: Run tests to verify failure**

Run:

```powershell
cargo test -p forge-web --test validate_json
cargo test -p forge-admin-runtime --test spec_field_enforcement
```

Expected: FAIL because `WebError::Validation` does not exist.

- [x] **Step 3: Implement mapping and serialization**

Keep `WebError::BadRequest` for non-field request-shape failures. Map
`AdminError::Validation` to `WebError::Validation`. Include details only for that variant.

- [x] **Step 4: Run tests to verify pass**

Run the two commands from Step 2.

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/contracts/forge-contracts/src/admin/validation.rs crates/runtime/forge-web/src/error.rs crates/runtime/forge-web/src/response.rs crates/runtime/forge-admin-runtime/src/error.rs crates/runtime/forge-admin-runtime/src/http.rs crates/runtime/forge-web/tests/validate_json.rs crates/runtime/forge-admin-runtime/tests/spec_field_enforcement.rs
git commit -m "feat: expose structured validation errors"
```

### Task 5: Emit Validation Constraints In OpenAPI

**Files:**
- Modify: `apps/forge-admin/server/src/openapi_catalog.rs`
- Modify: `crates/runtime/forge-web/src/openapi.rs`
- Test: `apps/forge-admin/server/tests/admin_spec_coverage.rs`

**Interfaces:**
- Consumes: `FieldSpec.validation`, `FieldSpec.default`, `FieldSpec.nullable`.
- Produces: per-field JSON Schema keywords `minLength`, `maxLength`, `pattern`, `minimum`,
  `maximum`, `enum`, `default`, and required-field lists.

- [x] **Step 1: Write failing OpenAPI assertions**

Build a spec with a required bounded string, an integer range, and an enum. Assert the
generated create schema contains the exact constraints and `required` entries.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --test admin_spec_coverage`

Expected: FAIL because constraints are absent.

- [x] **Step 3: Extend field schema generation**

Update `field_json_schema` to accept the full `FieldSpec` instead of only kind/nullable.
Apply constraints only when valid for the field kind. Keep `validation_failed` in the shared
error responses.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-admin-server --test admin_spec_coverage`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/src/openapi_catalog.rs crates/runtime/forge-web/src/openapi.rs apps/forge-admin/server/tests/admin_spec_coverage.rs
git commit -m "docs: emit admin validation constraints in openapi"
```

### Task 6: Document Compatibility

**Files:**
- Modify: `CHANGELOG.md`
- Modify: `docs/STABILITY.md`
- Modify: `docs/STANDARDS.md`

**Interfaces:**
- Produces: documented 0.1 compatibility behavior and validation contract.

- [x] **Step 1: Write the documentation assertions as a checklist**

Add explicit statements for field kinds, create/PATCH/PUT semantics, import behavior, error
code `validation_failed`, and the fact that existing metadata constraints are now enforced.

- [x] **Step 2: Verify links and identifiers**

Run: `rg -n "validation_failed|FieldValidation|PATCH|PUT" docs/STANDARDS.md docs/STABILITY.md CHANGELOG.md`

Expected: all three documents contain the relevant contract statements.

- [x] **Step 3: Commit**

```bash
git add CHANGELOG.md docs/STABILITY.md docs/STANDARDS.md
git commit -m "docs: publish admin validation contract"
```
