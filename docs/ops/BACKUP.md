# Backup and Retention

## Rehearsal (Task 33)

Operators should periodically prove dump → restore → boot on a **scratch**
database (never overwrite production with a restore rehearsal).

```powershell
# Source DB must be reachable (dev-admin-stack or staging replica).
$env:FORGE_DATABASE_URL = "postgres://postgres@127.0.0.1:55432/forge"
$env:FORGE_STORAGE_LOCAL_ROOT = "$PWD/.dev/files"
powershell -File scripts/backup-restore.ps1
# Unix twin:
# bash scripts/backup-restore.sh
```

What the script does:

1. `pg_dump` (custom format) of `FORGE_DATABASE_URL`
2. `createdb` + `pg_restore` into `forge_restore_<timestamp>`
3. Orphan object check: files under `FORGE_STORAGE_LOCAL_ROOT` must appear in
   `forge_files.stored_name` (ignores `uploads/` / `tmp/` intent prefixes)
4. `cargo test -p forge-contracts --test upgrade_formats` (0.1 format checksum)
5. Boots `forge-admin` against the scratch URL and waits for `/ready`
6. Drops the scratch database

Opt-outs:

| Env | Effect |
|-----|--------|
| `SKIP_BOOT=1` | Dump/restore + orphan + upgrade tests only |
| `FORGE_RESTORE_HTTP_PORT` | Port for scratch boot (default `13020`) |

Nightly / release: set `REQUIRE_BACKUP=1` so `scripts/ci.sh` runs the rehearsal
when Postgres tools are present.

## Agent runs (Plan 5 / feature `agent-run`)

When `[agent.runs]` is enabled and the host is built with `agent-run`:

| Object | Default retention | Notes |
|--------|-------------------|--------|
| Succeeded / Cancelled runs | 30 days | Purged with tenant-scoped artifacts under `run/{tenant}/{run_id}/…` |
| Failed runs | 90 days | Step checkpoints / traces kept for debugging; then purged |
| Artifacts | Follow object-store policy | Cross-tenant reads remain forbidden |

Retention job: `ops::run_retention_once` (in-process) or a scheduled worker calling the same policy against Postgres `agent_run` / `agent_run_step`.

## AI assistant conversations (feature `module-assistant`)

Assistant retention is owned by `forge.module.assistant`, not the business run
retention job:

- `AssistantAgentStore::retain_terminal` requires a terminal run;
- message, event, tool-result, effect, model-attempt, lease and control content
  is deleted for that run;
- `assistant_run_tombstone` retains only run/tenant/actor/conversation identity,
  terminal status, optional content-free audit references and deletion time;
- restoring a database backup must replay these tombstones before assistant
  history is exposed again.

## Database

Follow the platform Postgres backup cadence in your environment runbook. Prefer
logical dumps (`pg_dump --format=custom`) plus object-store snapshots of
`FORGE_STORAGE_LOCAL_ROOT` for local storage (including its `.forge-meta/`
sidecars) or the active S3 bucket. Run tables
(`agent_run`, `agent_run_step`) are absent when the feature is off — no empty
stubs in the 0.1.x binary.

Restore order: database first, then object bytes; then boot and hit `/ready`.
If metadata rows point at missing objects, download/list will fail closed — do
not delete `forge_files` rows to “fix” a partial restore.

## Eval evidence

Golden case-analysis fixtures live under `scripts/agent-eval/case-analysis/`. CI validates them with:

```bash
node scripts/agent-eval/run-agent-eval.mjs --dry-run
```
