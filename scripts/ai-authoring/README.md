# AI authoring evidence harness

Structural gates for Plan 3B Task 4. CI runs **fixture-negative** checks only.
A live AI authoring run is optional evidence under `evidence/`.

## Usage

```powershell
powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario incomplete
powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario dictionary-crud
powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario AllFixtures
```

`-Scenario incomplete` must **fail** (negative harness).
Other fixture scenarios must **pass** structural checks.

## Scenarios

| Id | Intent |
|----|--------|
| `incomplete` | Deliberately broken fixture (missing required files) |
| `dictionary-crud` | Basic dictionary CRUD Module shape |
| `refund-approval` | No-CRUD refund approval Command |
| `event-consumer` | Event consumer with idempotency |
| `remove-module` | Optional Module removal / strip |

## What the checker does

- Loads `scenarios/<id>.md` front-matter (`required_files`, `rejected_patterns`, `gates`)
- Asserts required paths exist under `fixtures/<id>/`
- Scans fixture text for rejected patterns (generators, Extension*, second DI, …)
- Optionally runs listed gate commands when `-RunGates` is set

It does **not** grep for a preferred implementation body.
