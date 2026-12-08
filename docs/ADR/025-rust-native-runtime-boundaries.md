# ADR-025: Rust-native runtime boundaries

**Status:** Accepted  
**Date:** 2026-12-08  
**Supersedes:** ADR-021 §8 runtime-container wording only  
**Depends on:** ADR-021, ADR-022, ADR-023, ADR-024

## Context

ADR-021 adopted the Module / Bundle / Profile vocabulary from a runtime plugin
system. The composition vocabulary is useful, but carrying over its dynamic
runtime container, linear route dispatcher, and client-side cache implementations
created avoidable Rust-specific problems:

- production requests linearly scanned route patterns before reaching Axum;
- the service container implemented scoped/transient lifetimes and a dependency
  graph that production never used;
- page resources duplicated TanStack Query cache and invalidation behavior.

## Decision

1. **Axum owns HTTP matching.** The Axum adapter builds a native route tree from
   Forge's route metadata collection. Production request routing must not
   linearly scan patterns. `forge_web::Router` remains a route/document
   collection and compatibility API until the HTTP abstraction can be removed
   without a second migration.
2. **Services are immutable startup singletons.** Service factories execute
   during module assembly, fail startup on construction errors, and resolve
   synchronously after the registry is sealed. Do not add scoped/transient
   lifetimes or a parallel dependency graph without a concrete runtime
   requirement and a new ADR.
3. **TanStack Query owns page-resource caching.** Query keys encode every input
   that changes the response. Do not add resource-level memory caches, race
   counters, or manual invalidation maps beside QueryClient.
4. **Module / Bundle / Profile remains the composition model.** Feature-gated
   Modules, Seams, typed Contributions and `-api` contract crates remain valid.
   The decision above changes runtime implementation authority, not the
   composition vocabulary.
5. **Module discovery is explicit.** The product host owns a Cargo
   feature-gated Module table. Do not hide Module identity behind link-time
   inventory registration.

## CRUD controller boundary

The specialized CRUD `ProTable` controller still owns tree mode, pagination,
row mutations and saved views. Its cache storage is QueryClient-backed; it must
not grow a second cache implementation.

## Consequences

- Route matching uses Axum's `matchit` tree, static-over-parameter precedence,
  native method fallback and wildcard support.
- Missing service construction fails before the listener starts.
- Request handlers no longer allocate a DI scope.
- Query cache must be cleared when the authenticated identity changes.
