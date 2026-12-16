---
status: active
audience: operator
title: Forge troubleshooting guide
---

# Troubleshooting

Start with the process output and the resolved Profile. Most boot failures are
intentional fail-closed checks, not transient errors.

```powershell
cargo run -p forge-admin-server --bin forge-admin -- --check-profile
cargo run -p forge-admin-server --bin forge-admin -- --list-modules
Invoke-RestMethod http://127.0.0.1:3020/health
Invoke-RestMethod http://127.0.0.1:3020/ready
```

`/ready` returns `{ ready, checks: { db, object_store, job_queue } }` — a single
`false` check yields HTTP 503. Symptom runbooks:
[ops/RUNBOOKS.md](ops/RUNBOOKS.md). Alert thresholds:
[ops/DASHBOARDS.md](ops/DASHBOARDS.md).

## Boot and configuration

| Symptom | Likely cause | Action |
|---------|--------------|--------|
| `FORGE_DATABASE_URL is required` | Local Cargo process did not load `.env` | Export the variable or use Docker Compose |
| `FORGE_ADMIN_PASSWORD is required` | Missing seed password | Set the variable before first boot |
| Password rejected as weak | Known weak value or policy failure | Use at least eight characters with letters and digits |
| `FORGE_METRICS_TOKEN is required` | Non-loopback bind without metrics auth | Set a token or bind to loopback for local work |
| `feature ... is missing` / profile feature error | Profile enables uncompiled Module | Add the matching Cargo feature or remove the Module row |
| `MissingSeam` / seam preflight failure | `requires` has no provider | Enable/fix the provider Module or the descriptor |
| `[ai]` validation error | Invalid slim `[ai]` (`enabled` / `bootstrap_seed`) | Fix Profile TOML; configure connections in AI Admin |
| `feature assistant ...` / missing credentials | Assistant compiled but no usable credential | Add vault credentials on an AI Connection |
| Storage provider apply failed | Bucket/endpoint/credentials/addressing style invalid | Fix the provider in Admin → File storage and run save/test; the previous active provider remains selected |
| Local upload URL rejected as expired | Upload-intent TTL from the Admin upload boundary elapsed | Request a new upload intent |
| Verification code returns 403 in test mode | Destination is not provisioned as a test-only member | Mark the member test-only under Members, then add it to the channel allowlist |
| SMS provider accepted configuration but verification does not send | Approved verification template ID/Code is missing or incorrect | Fix `template_code` / `template_id` in the active SMS provider |
| Campaign SMS channel disabled / publish rejected | Missing `sms_mapping` or opt-out mode on the messaging template for that intent | Edit **Messaging → Templates**, set provider mapping + opt-out, then retry |
| Marketing email channel disabled / unsubscribe unavailable | Missing `FORGE_MESSAGING_UNSUBSCRIBE_KEY` or `FORGE_PUBLIC_URL` | Set both env vars; marketing email stays off until configured (boot continues) |
| Delivery stuck `uncertain` | Ambiguous provider response or expired send lease | Use manual retry from deliveries; uncertain rows are not auto-retried |
| Marketing skipped but transactional still expected | Recipient is suppressed / opted out for marketing | Check suppressions; transactional intent is not blocked by marketing opt-out |
| Email channel unselectable in campaigns | SMTP not configured / not the active default | Configure and enable SMTP under Integrations, then refresh capabilities |
| Test code exists but cannot be revealed | Missing `integrations.verification_test.reveal` permission or code expired | Grant the dedicated permission and generate a fresh code |
| Verification rate limit persists after restart | Expected: limits are stored in PostgreSQL | Wait for the window/cooldown or adjust the policy through a migration-backed change |
| `FORGE_VERIFICATION_PEPPER required` | Non-loopback process has no verification pepper | Set an independent high-entropy pepper and restart |

## Database and migrations

### Connection fails

Verify the database URL from the same shell that launches the API. Docker
Compose uses the service name `postgres` inside the network; a host process uses
`127.0.0.1` or the published port.

### Migration checksum mismatch

Each ledger owner has a single `schema-baseline` at version 1. A checksum
mismatch means the running binary's baseline differs from the database that
applied it. Do not edit published SQL to silence the check: restore the matching
baseline or recreate the database from the intended baseline. See
[`UPGRADING.md`](UPGRADING.md).

### Seeding did not update data

Seeders are checksum-aware. `FORGE_RUN_SEEDS=0` disables product seeding, and
`FORGE_SEED_FORCE=1` forces re-execution when intentionally changing a seed.

## Login and sessions

- Captcha is on by default. Set `FORGE_CAPTCHA=off` only in a controlled test
  environment; machine smoke tests cannot solve the image challenge.
- Behind HTTPS, verify `FORGE_PUBLIC_URL` and the Secure-cookie posture.
- A 401 after a password or permission change can be expected: session
  invalidation checks `perm_version` and user status.
- If proxying, ensure `X-Forwarded-*` are overwritten by the edge before setting
  `FORGE_TRUST_FORWARDED=1`.

## Frontend

### The UI loads but API calls fail

- Confirm the API is on `3020` or update the Vite proxy.
- Keep browser requests same-origin through the web server/proxy.
- Confirm the browser is sending the HttpOnly session cookie.
- Check browser origin against WebSocket and C-end CORS allowlists.

### Menu or page is missing

1. Confirm the Module is enabled in the resolved Profile.
2. Confirm the feature was compiled into the binary.
3. Export the Admin schema.
4. Regenerate the web spec.
5. Check that `component_key` exists in `apps/forge-admin/web/src/runtime/registry.ts`.

### Schema drift failure

Regenerate the committed schema and generated client/types instead of editing
the checksum by hand.

## AI surfaces

See also [`ops/AI-MODEL-GATEWAY.md`](ops/AI-MODEL-GATEWAY.md).

### AI pages exist but assistant turn routes are missing

AI Admin pages require `--features module-ai` and an enabled `forge.module.ai`
row. Assistant turns additionally need `--features module-assistant` **and** a
Profile that enables `forge.module.assistant` (for example
`--profile apps/forge-admin/profile.assistant.toml`). Compiling the feature
alone does not mount routes. Legacy `POST /admin/assistant/chat` is deleted;
use `POST /admin/assistant/conversations/{id}/turns`.

### `missing credentials for ...`

Add or rotate a credential on the AI Connection (vault-backed). Profile TOML
must not hold raw provider keys.

### `route not found` / no eligible deployment

The RouteKey is missing or no enabled Deployment satisfies Operation and
capability requirements. Fix route targets / capabilities in AI Admin
(**Routes** / **Models**).

### KB search returns no documents

Only Markdown files with recognized front matter are indexed:

```markdown
---
audience: public
title: Example
---
```

Allowed audiences are `public`, `customer`, and `operator`. Run
`node scripts/kb/index-docs.mjs`, confirm it indexes at least one document, and
restart or reload the host as appropriate.

### Assistant proposes a mutating tool

Confirm through the approval card (run id + tool call key only). Approval
commits a decision and wakes the leased driver; it never executes the tool.
HTTP `409` with `run_waiting_approval` / `run_active` means another turn owns
the conversation — do not start a second turn.

## HTTP, files, and realtime

| Symptom | Check |
|---------|-------|
| `413` on upload | Admin upload boundary / named policy max size, deployment envelope `FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES`, and reverse-proxy body limit |
| Upload format rejected | Admin upload boundary / named policy allowed formats (format catalog) |
| Direct upload fails with CORS / network hint | Bucket CORS (`PUT` + `content-type`), Admin UI origin, and S3 `public_endpoint` / `direct_upload`; or turn direct upload off to force API proxy |
| Complete times out after a large direct PUT | Raise the reverse-proxy read/body timeouts; completion streams and hashes the object, so declare `expected_sha256` on the intent when possible |
| Soft-deleted file still in object storage | Expected until `storage.purge_deleted` runs (default 7-day retention) |
| Cross-tenant file 404 with `access.all` | Tenant attrs still scope listing/download; `*` bypasses tenant filter |
| WebSocket upgrade rejected | Origin allowlist, proxy Upgrade/Connection headers, and same-origin host |
| SSE buffers/stalls | Disable proxy buffering and preserve `text/event-stream` |
| `/docs` missing | Loopback-only default; set `FORGE_EXPOSE_DOCS=1` only when intended |
| `/metrics` unauthorized | Send `Authorization: Bearer $FORGE_METRICS_TOKEN` |
| `/ready` 503 | Inspect `checks.db` / `object_store` / `job_queue`; fix the false dependency |
| Worker silent / no HTTP | Check `FORGE_WORKER_PROBE_PATH` mtime; restart `--role worker` |

## Gather a useful failure report

Collect:

- the exact failing command
- `--check-profile` output with secrets removed
- API startup log lines around the first error
- OS, Rust, Node/pnpm, PostgreSQL, and Redis versions
- whether Docker Compose or a local process is used
- expected behavior and smallest reproduction

Never paste session cookies, API keys, provider keys, database passwords, MFA
peppers, vault contents, or unredacted customer data into an issue.
