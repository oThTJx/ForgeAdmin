# Model evaluation gate

CI runs the deterministic fixture suite:

```bash
node scripts/model-eval/run.mjs --dry-run
```

Fixtures bind to a `route` (RouteKey), not the removed Purpose field.

Provider protocol coverage lives in:

```bash
node scripts/model-conformance/run.mjs --dry-run
```

Live-model runs are optional evidence packages (not required CI).
