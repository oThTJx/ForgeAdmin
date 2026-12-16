# Platform performance baselines (2026-12-01)

Recorded after Plan 06 Task 5 scaffolding. Absolute numbers are machine-
dependent; CI fails on functional regressions (duplicate claims, unique-key
races) via `forge-bench` reliability tests—not microbenchmark jitter.

## How to measure

```bash
cargo bench -p forge-bench --no-run
cargo bench -p forge-bench
powershell -File scripts/load-admin.ps1 -DryRun
powershell -File scripts/check-multi-instance.ps1
```

## Profiles

| Profile | Command / fixture | Soft threshold (debug, warm) | Notes |
|---------|-------------------|------------------------------|-------|
| Admin list | `BENCH_LIST_ROWS=10_000`, page 50 | p95 ≤ 2500 ms | Full load profile targets 1M rows via `FORGE_LOAD_ROWS` |
| Admin export | 500 notes → xlsx | compile + functional | Import/export correctness covered in admin-runtime tests |
| Job claim | enqueue+dequeue 1k | throughput local only | Lease prevents double claim |
| Unique enqueue | 32–64 workers, one key | exactly 1 `Enqueued` | Soft p95 ≤ 50 ms per contention round |
| Agent resume | `AgentRunState` to/from JSON | p95 ≤ 25 ms | Format version fail-closed |

## Concurrency invariants (must hold)

- Unique job key: at most one pending/running winner under contention.
- Concurrent `dequeue` never returns the same job id twice under a live lease.
- Delayed jobs (`available_at`) are not claimable early.
- Concurrent Admin list readers return consistent page sizes.
- Session invalidation remains covered by `forge-auth` session suites.

## Regression policy

- Fail CI when reliability tests fail.
- Do **not** fail CI on absolute Criterion timings across runners.
- Update this file when intentional workload changes land; bump soft ceilings only with rationale.
