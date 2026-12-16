> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Named Routes And URL Generation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Add named routes and safe relative/absolute reverse URL generation without changing route matching or introducing a second router.

**Architecture:** Extend the existing `forge-web::Router` with optional route names. Build an immutable `UrlGenerator` from the assembled router and validate duplicates at host startup.

**Tech Stack:** Rust 1.85, `percent-encoding`, existing forge-web Router and host config.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- No second HTTP framework or router.
- Route matching behavior remains unchanged.
- Relative URLs begin with `/`.
- Absolute URLs use validated `FORGE_PUBLIC_URL`.
- Missing and unused parameters are errors.
- Duplicate names fail startup, not the first request.

## Review Focus

- A static route shadows a parameter route because naming changed dispatch order.
- Two routes share a name and one silently wins.
- A path parameter containing `/`, spaces, or Unicode is not encoded.
- A nested route loses its route name or prefix.
- An invalid public base URL starts successfully and emits malformed links.

Each focus has an assertion in Tasks 1-3.

---

### Task 1: Add Names To Router Registration

**Files:**
- Modify: `crates/runtime/forge-web/src/router.rs`
- Modify: `crates/runtime/forge-web/src/lib.rs`
- Test: `crates/runtime/forge-web/tests/route_metadata.rs`
- Test: `crates/runtime/forge-web/tests/nest_router.rs`

**Interfaces:**
- Produces:

```rust
pub struct Route {
    pub name: Option<String>,
    pub method: Method,
    pub pattern: Arc<str>,
    pub handler: Arc<dyn ErasedHandler>,
}

impl Router {
    pub fn named(
        self,
        name: impl Into<String>,
        method: Method,
        pattern: impl AsRef<str>,
        handler: Arc<dyn ErasedHandler>,
    ) -> Self;
}
```

- [x] **Step 1: Write failing router tests**

Assert `named` preserves method/pattern, `nest` prefixes the pattern while retaining the name,
and `/users/me` still wins over `/users/{id}`.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-web --test route_metadata --test nest_router`

Expected: FAIL because `Router::named` does not exist.

- [x] **Step 3: Add optional route names**

Construct unnamed routes with `name: None`. Have `named` call the normal route insertion path
with `Some(name)`. Do not change dispatcher iteration order.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-web --test route_metadata --test nest_router`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-web/src/router.rs crates/runtime/forge-web/src/lib.rs crates/runtime/forge-web/tests/route_metadata.rs crates/runtime/forge-web/tests/nest_router.rs
git commit -m "feat: add named routes"
```

### Task 2: Implement Reverse URL Generator

**Files:**
- Create: `crates/runtime/forge-web/src/url.rs`
- Modify: `crates/runtime/forge-web/src/lib.rs`
- Modify: `crates/runtime/forge-web/Cargo.toml`
- Test: `crates/runtime/forge-web/tests/url_generator.rs`

**Interfaces:**

```rust
pub struct UrlGenerator { /* named patterns + optional public base */ }

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UrlError {
    #[error("duplicate route name: {0}")]
    DuplicateName(String),
    #[error("unknown route: {0}")]
    UnknownRoute(String),
    #[error("missing route parameter: {0}")]
    MissingParameter(String),
    #[error("unused route parameter: {0}")]
    UnusedParameter(String),
    #[error("route pattern must not contain a query string: {0}")]
    InvalidPattern(String),
    #[error("invalid public base URL")]
    InvalidBaseUrl,
}

impl UrlGenerator {
    pub fn try_from_router(router: &Router) -> Result<Self, UrlError>;
    pub fn with_base(mut self, base: &str) -> Result<Self, UrlError>;
    pub fn relative(&self, name: &str, params: &[(&str, &str)])
        -> Result<String, UrlError>;
    pub fn absolute(&self, name: &str, params: &[(&str, &str)])
        -> Result<String, UrlError>;
}
```

- [x] **Step 1: Write failing generator tests**

Cover exact substitutions:

```rust
assert_eq!(
    generator.relative("user.show", &[("id", "a b/c")]).unwrap(),
    "/users/a%20b%2Fc"
);
```

Also assert duplicate names, unknown route, missing parameter, extra parameter, nested route
paths, `?` pattern rejection, and `https://example.com/base/` producing
`https://example.com/base/users/42`.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-web --test url_generator`

Expected: FAIL because `UrlGenerator` does not exist.

- [x] **Step 3: Implement the generator**

Build a `BTreeMap<String, Arc<str>>`; never overwrite duplicates. Parse base URLs with
`http::Uri`, require scheme and authority, reject patterns containing `?`, and trim exactly one
trailing slash before joining. Percent-encode path values with the path segment encode set.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-web --test url_generator`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-web/src/url.rs crates/runtime/forge-web/src/lib.rs crates/runtime/forge-web/Cargo.toml crates/runtime/forge-web/tests/url_generator.rs Cargo.lock
git commit -m "feat: add reverse url generator"
```

### Task 3: Wire Product URL Configuration

**Files:**
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `.env.example`
- Modify: `templates/admin-app/src/main.rs`
- Test: `apps/forge-admin/server/src/config.rs`

**Interfaces:**
- Consumes: `UrlGenerator::try_from_router` and `UrlGenerator::with_base`.
- Produces: `FORGE_PUBLIC_URL`, validated during host startup, and a DI singleton
  `Arc<UrlGenerator>`.

- [x] **Step 1: Write failing startup/config tests**

Assert a missing public URL leaves relatives usable, a valid base yields absolute URLs, and an
invalid base fails `AppConfig::from_env`.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --bin forge-admin`

Expected: FAIL because the setting and generator binding are absent.

- [x] **Step 3: Implement host configuration and naming**

Use exactly `host.health`, `host.ready`, and `host.metrics` as the first named host routes.
Build the generator after router assembly and before binding the DI container. Register it as
`Arc<UrlGenerator>`.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-admin-server --bin forge-admin`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/app.rs templates/admin-app/src/main.rs .env.example
git commit -m "feat: wire forge public url generation"
```

### Task 4: Publish Usage Guidance

**Files:**
- Modify: `docs/UPGRADING.md`
- Modify: `docs/STANDARDS.md`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Produces: named-route conventions and host configuration guidance.

- [x] **Step 1: Add the documentation checklist**

Document name format (`resource.action`), parameter requirements, public URL configuration, and
the rule that redirects/notifications use the generator rather than string concatenation.

- [x] **Step 2: Verify references**

Run: `rg -n "FORGE_PUBLIC_URL|UrlGenerator|resource.action" docs/UPGRADING.md docs/STANDARDS.md CHANGELOG.md`

Expected: all concepts are present.

- [x] **Step 3: Commit**

```bash
git add docs/UPGRADING.md docs/STANDARDS.md CHANGELOG.md
git commit -m "docs: publish route naming conventions"
```
