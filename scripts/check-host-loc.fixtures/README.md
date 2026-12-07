# Host LOC soft-budget fixtures (ADR-024)

`oversize-wiring.rs` is a synthetic >400-line file used by:

```powershell
powershell -File scripts/check-standards.ps1 -Fixture host-loc-oversize
```

Expected: the fixture path fails the soft budget (exit non-zero unless allowlisted).
