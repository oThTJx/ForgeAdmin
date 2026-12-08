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
   linearly scan patterns. `forge_web::Router` is a route/document collection
   only; it has no request matcher or linear `dispatch` fallback.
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
5. **Module discovery is explicit.** `modules.toml` generates the Cargo
   feature-gated product registry. Do not hide Module identity behind link-time
   inventory registration or hand-maintain a second module match.
6. **Contributions are a fixed aggregate.** Module registration returns
   `forge_assembly::ModuleContributions` with concrete fields. Do not
   reintroduce a `TypeId -> Box<dyn Any>` bag or downcast-based contribution
   registry.

## CRUD controller boundary

The specialized CRUD `ProTable` controller owns only presentation behavior such
as tree mode, row mutations, and saved views. TanStack Query owns list data,
pagination/filter/sort identity, invalidation, and relationship option loading.
It must not grow a second cache implementation.

## Consequences

- Route matching uses Axum's `matchit` tree, static-over-parameter precedence,
  native method fallback and wildcard support.
- Missing service construction fails before the listener starts.
- Request handlers no longer allocate a DI scope.
- Query cache must be cleared when the authenticated identity changes.
