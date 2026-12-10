---
audience: operator
title: Forge Admin user guide
---

# Forge Admin user guide

Forge Admin is the product UI for operators. The exact menu depends on the
enabled Modules and the signed-in user's permissions, but the main workflows are
consistent across deployments.

## Sign in and navigation

Open the Admin UI and sign in with the username and password provisioned by the
deployment. The default seed user is `admin`, created only when missing.

After login:

- the sidebar contains the Modules and resources permitted for the current user
- the header provides global search, notifications, language, theme, and optional
  assistant entry points
- multi-tabs preserve recent work areas
- the account menu opens profile, security, and sign-out actions

Buttons and pages are permission-filtered. A hidden action is not a security
boundary by itself; the server re-checks every request.

## Dashboard and monitoring

The dashboard summarizes permitted operational data such as counts, trends,
jobs, and recent activity. Dashboard cards may differ between Profiles and
Modules.

Useful operational areas include:

- **Audit**: administrative changes and security-sensitive actions
- **Login logs**: authentication attempts and failures
- **Sessions**: active sessions and administrative revocation
- **Server monitor**: process/runtime visibility for permitted operators
- **Jobs**: scheduled and queued work, registered handlers, failures, and dead
  letters

## Identity and access

System administration typically includes:

- users
- roles and permissions
- departments and department scope
- sessions
- login logs
- password/security profile

Recommended practice:

1. Create roles around job responsibilities.
2. Grant the smallest resource/action/scope combination.
3. Use department or all-data scopes intentionally.
4. Verify new users with a non-admin account.
5. Revoke sessions after a high-impact permission change.

Enterprise deployments can expose TOTP MFA, WebAuthn passkeys as an Admin login MFA
factor (scoped Stable: ES256, origin-bound; loopback soft enroll for demos), API keys,
and security status. See [`ops/ENTERPRISE-AUTH.md`](ops/ENTERPRISE-AUTH.md).

## Menus

Open **Identity & access → Menus** (requires menu permissions). The dedicated
tree page replaces the old generic CRUD dialog for menus.

Operators can:

1. Create a **directory**, **menu**, or **link** (external URL; optionally
   iframe).
2. Pick or clear an Iconify icon (Remix / Lucide).
3. Toggle **enabled** (authorization / routing) vs **visible** (sider and
   command palette only). Hidden menus remain reachable by URL when enabled and
   granted.
4. Configure route query parameters, active-path highlighting, static text/dot
   badges, and tab behavior (keep-alive, fixed, hidden). Badges render on the
   sider and on an open tab; text takes precedence over a dot.
5. The editor only shows controls valid for the selected type, and the server
   enforces the same field contract.
6. Drag siblings to reorder; cross-parent drops are rejected.
7. Edit module-owned (built-in) rows; delete stays blocked — Modules remove
   those entries through seed sync.

On **Roles**, check menus in the shared tree (enabled rows only, including
hidden). Empty `menu_ids` with no `*` permission yields an empty sider after
upgrade until an admin grants menus or seeder v9 backfills empty roles once.

## Resource management

Data resources are derived from the enable Admin schema. A resource page generally
supports:

- search and field-aware filters
- saved views
- create, edit, detail, and delete according to permissions
- batch delete within server limits
- Excel import/export where enabled
- optimistic-lock conflict handling
- recycle/restore/purge for soft-delete resources

Import and export inherit the current filters and data scope. Import validates
each row and reports failed rows; it does not convert row failures into a silent
partial success.

## Files

The file area supports metadata listing, upload, and download. Depending on
deployment and storage driver:

- local storage serves private downloads through the application
- Local and S3 uploads use expiring, owner-bound, size-bounded API-proxy intents
- file size, formats, and image limits come from Admin → File storage → Upload
  policies (global boundary + named purpose policies)

If an upload is rejected, open Upload policies and check the boundary / default
policy size and format catalog. Product surfaces bind purpose on the server;
the Files library uses the effective `default` policy and shows dynamic size /
format hints from `capabilities`.
before retrying.

## Messaging

The messaging Module can expose:

- an operator inbox
- campaigns and audience targeting
- delivery jobs
- channel configuration and delivery status

Campaign delivery is asynchronous. A successful submit means the work was
accepted, not necessarily delivered to every recipient. Use delivery status and
job history for the final result.

## Integrations and AI configuration

The integrations area stores connection metadata and write-only secrets used by
optional drivers, such as email, SMS, object storage, and channels.

Email, SMS, and storage keep multiple saved providers but only one active
default. Channel providers are complementary and may stay enabled together
(for example Official Account + Mini Program).
The workbench keeps these states explicit:

- **Not configured**: no saved connection.
- **Standby**: saved but not the active driver.
- **Needs verification**: active or saved configuration has not been tested.
- **Verified**: the latest delivery or storage probe succeeded.
- **Configuration validated**: required material and credentials are complete;
  this is not a connectivity claim for providers without a live probe.
- **Failed**: runtime apply or the latest probe failed.

Save changes before testing. Saving new credentials rotates the stored secret
without returning plaintext to the browser. Clearing a required credential can
move an active provider to standby if the live driver cannot be rebuilt.

Email and SMS verification codes share one test policy. Enable **Test mode**
to route every code to the local test inbox. Add recipients to the test
allowlist when only those recipients should use the inbox while test mode is
off. Test delivery never calls the provider and never returns the code from a
public API; authorized operators can reveal it from the audited test inbox.
Only members explicitly marked **test-only** can authenticate with a test code.

Aliyun and Tencent SMS require approved verification templates. SMTP requires
STARTTLS or implicit TLS; plaintext SMTP is not offered. Generic SMS campaigns
remain unavailable until a separate campaign-template contract is configured.

Payment configuration lives under **Infrastructure → Payment configuration**
and uses the same application record as channel/login. Enter each provider
AppID once, then bind an existing application to an existing merchant
credential and add the required payment scenes.

AppID, provider application type, merchant ID, callback public ID, binding
relation, provider, and payment scene are immutable after creation. If one of
those values must change, create a new application, merchant, binding, or
payment method instead. This preserves reconciliation context for payments
already in flight.

Payment attempts, callbacks, reconciliation, and refunds are on the separate
**Payment operations** page. Provider callbacks use binding-specific public
URLs; old global payment provider cards and fixed callbacks no longer exist.
Pending or unknown attempts can be reconciled from the operations page.
Applied notifications can be redriven when settlement delivery must be
retried; the business settlement handler is idempotent.
Stale in-flight submissions are recovered automatically by the scheduled
payment recovery job.

For AI operations (Module `forge.module.ai`):

- **Connections** define provider base URLs and credential pools (vault secrets).
- **Models** declare one Operation per Deployment, capabilities, and billing.
- **Routes** bind RouteKeys to ordered Deployments, prompt bindings, and budgets.

Use **resolve preview** or connection **test** before enabling an assistant in
production. Keep secrets in the vault; never copy them into tickets.

See [`AI-PLATFORM.md`](AI-PLATFORM.md) and
[`ops/AI-MODEL-GATEWAY.md`](ops/AI-MODEL-GATEWAY.md).

## Operator assistant

When the assistant feature is enabled and the user has access, the assistant can:

- answer from permitted product documentation
- search permitted resources through projected tools
- propose a mutating or destructive action for explicit confirmation
- escalate or hand off when configured

The assistant acts as the current user. It cannot grant itself permissions and
it should not be treated as an unrestricted administrator.

When a confirmation dialog appears, review the tool, target, and arguments. Do
not approve an action you would not perform directly through the corresponding
resource page.

## Tasks and durable runs

Jobs are best for isolated background work such as delivery, retention, or
scheduled synchronization. Durable runs are for resumable multi-step work with
checkpoints, human review, and artifacts.

Operators should distinguish:

- queued: accepted but not started
- running: currently leased/executing
- waiting/review: human action required
- succeeded/failed/cancelled: terminal states
- retry/dead-letter: failed execution requiring intervention

Use run detail and review screens rather than replaying side-effecting steps
manually.

## Public help content

Documentation intended for customer search must carry `audience: public` or
`audience: customer` front matter. Operator procedures must use
`audience: operator` so they can be filtered out of customer answers.

Do not put secrets, customer data, or internal incident details in searchable
help documents.
