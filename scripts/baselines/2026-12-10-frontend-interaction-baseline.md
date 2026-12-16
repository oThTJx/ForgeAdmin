# Frontend interaction baseline (2026-12-10)

Recorded after S7/S8 (Tasks 24–30, P1–P10). Numbers come from
`apps/forge-admin/web/tests/perf/interaction-budget.test.tsx` (React Profiler
commit counts). Absolute `actualDuration` varies by machine; commit counts are
the durable signal for later S9 tasks.

## Scenarios

| Scenario | Probe | Commit budget (ratchet) | Notes |
|---|---|---|---|
| Menu / list search 10 chars | `SearchHarness` controlled filter | ≤ 14 commits | No `useDeferredValue` yet (R4) |
| Table page flip | `PagerHarness` | ≤ 4 commits | keepPreviousData retained |
| Tab switch | covered by layout keep-alive tests | — | Activity + `refetchOnMount: false` |
| Assistant 1-char / stream | R3 already landed (`onEvent`) | — | See `tests` under assistant |

## Already landed before S9

- **R2 (partial):** close/refresh no longer call `QueryClient.clear()`; refresh uses `invalidateActiveQueries` (still global — tighten to `type: "active"` in R2 follow-up).
- **R3:** `followAssistantEvents({ onEvent })` streams deltas as they arrive (`76a5e1a`).

## Follow-ups

- R2: scope invalidation to active observers / tab.
- R4: `useDeferredValue` on menu search + memoized columns.
- R9: lint/gate for debounce / transition / deferred usage on hot paths.
