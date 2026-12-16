> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Typed runtime cutover design

**Status:** Implemented (ADR-025). Approved by the user's explicit "continue and
remove the old compatibility path" request.

**Date:** 2026-12-08

## Intent

Finish the migration from Forge's dynamic runtime framework to native Rust
boundaries. The finished state must have one implementation of each runtime
concern:

- Axum and Tower own HTTP matching, extractors, responses, middleware, and
  service composition.
- Modules receive concrete, typed startup services. Request-time `TypeId`
  lookup and `Inject<T>` do not exist.
- Contributions are one concrete aggregate with fixed fields. They are not a
  `TypeId -> Box<dyn Any>` bag.
- The product host uses a generated, Cargo-feature-gated module table. No
  link-time inventory registration exists.
- TanStack Query owns CRUD list data, relationship options, pagination,
  invalidation, and identity-scoped cache cleanup.

## Non-goals

- Preserve source compatibility with deleted runtime APIs.
- Add a second HTTP framework or a new top-level composition noun.
- Change Module / Bundle / Profile / Seam / Contribution vocabulary.
- Keep old tests or examples alive solely to exercise deleted abstractions.

## Architecture

### Services

Each Module is constructed with a concrete state value containing the services
it needs. The Module builds its Axum router from that state and applies the
state before contributing the router to the host. The host may instead use
typed Axum state extractors, but no generic `Any`/`TypeId` service locator is
available.

The host creates one immutable `HostServices` value. Optional module slots are
explicit optional fields. Platform-wide middleware receives concrete shared
objects through typed middleware state or extension values installed by the
host.

### Contributions

`forge-assembly` defines the fixed `ModuleContributions` aggregate:

- public and protected HTTP routers
- menu seeds
- permission codes
- Admin resources and resource providers
- migrations
- job handlers
- durable run kinds
- metrics
- UI slots
- capability bindings
- typed cross-module hooks required by current modules

Modules return this aggregate from their contribution step. The host merges
fields directly. Missing required families fail closed at assembly.

### Module registry

`modules.toml` remains the single module table. A checked-in generator emits a
Rust registry containing:

- module id
- descriptor function
- concrete build function
- Cargo feature gate

The generated file is verified by a structural check so manual edits fail CI.

### HTTP

`crates/runtime/forge-web` is deleted. The Axum adapter remains only as a thin
bundle of Tower middleware and server helpers built on Axum types. Business
handlers use `axum::Json`, `axum::extract::{Path, Query, State, ...}` and
`IntoResponse`. `RequestEnv`, custom extractors, custom response bodies,
`HandlerFn`, and the linear path matcher are removed.

Route documentation and named-route lookup remain metadata around the native
Axum route tree. They do not implement a parallel matcher.

### CRUD frontend

`useListSurface` is deleted. CRUD list queries use TanStack Query with a stable
key hierarchy:

```text
["admin", "resource-list", resourceId, { page, pageSize, q, filters, sort }]
```

Mutation success invalidates that resource prefix. Relationship options use
TanStack Query too. No module-level request cache, race counter, or manual
storage of query results remains.

## Acceptance

The cutover is complete only when all of the following hold:

- `rg` finds no `Inject`, `RequestEnv`, `TypeId` contribution registry,
  `inventory`, `useListSurface`, or `resource-cache` in production source.
- Production routing is a native Axum route tree.
- Contribution construction and host consumption both name fixed fields.
- The generated module registry is the product host's only module discovery
  path.
- The focused Rust and frontend suites pass.
- Standards, dependency, frontend, and documentation gates pass.
