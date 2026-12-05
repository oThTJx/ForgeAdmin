# Model evaluation gate (Plan 3A)

CI runs the deterministic fixture suite:

```bash
node scripts/model-eval/run.mjs --dry-run
```

Live-model runs are optional evidence packages (not required CI). A model id
change for a purpose must keep the affected fixture green.
