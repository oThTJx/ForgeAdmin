---
status: active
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
2. Grant the smallest set of menu/button nodes the role needs.
3. Choose the data scope intentionally (see below).
4. Verify new users with a non-admin account.
5. Revoke sessions after a high-impact permission change.

### Roles and data scope

A role grants **menu and button nodes**; the permission codes come from those
nodes, so the role editor and the navigation tree can no longer disagree. Every
role belongs to one **product**:

- **System roles** — `sys:{product}` for the deployment and
  `{tenant}:sys:{product}` for a tenant — are derived from the product
  definition (its applications, menu ceiling and Hosted features). They are
  read-only: saving the product recomputes them, and unassigning a product
  withdraws its roles and sessions.
- **Business roles** are created inside the current product. Their grants must
  stay inside that product's menu ceiling; the product field is fixed to the
  bound product (a deployment role names its product when created).

The role form carries:

- **Status** — `active` / `disabled`. A disabled role contributes neither
  permissions nor data scope; disabling re-materializes every holder immediately
  (their sessions are revoked).
- **Granted nodes** — a searchable tree of directories, pages, and buttons.
  Buttons show their permission code as a badge. Ticking a directory/page grants
  the page node; ticking a button grants that action.
- **Data scope** — `all` > `dept_and_sub` > `dept` > `custom` > `self`. With
  several active roles your effective scope is the widest one; `custom` unions
  the selected departments of every `custom` role.

`data_scope` is an identity attribute (`data_scope`, `data_scope_depts`,
`dept_id`, `dept_scope`), not a permission code: `{resource}.scope.*` codes were
removed. A resource that does not declare the column a scope needs (for example
`dept_id` for a department scope, `owner_id` for `self`) falls back to **no
records** rather than to everything.

The seeded `admin` account is the super administrator: its `is_super_admin` flag
is the only source of the `*` wildcard. It cannot be deleted, disabled, or have
its privileged fields changed (`403 builtin_user_protected`), and you can never
remove, disable, or demote the last active super administrator
(`403 last_super_admin`) or delete yourself (`403 self_delete`). No role grants
`*`.

Enterprise deployments can expose TOTP MFA, WebAuthn passkeys as an Admin login MFA
factor (scoped Stable: ES256, origin-bound; loopback soft enroll for demos), API keys,
and security status. See [`ops/ENTERPRISE-AUTH.md`](ops/ENTERPRISE-AUTH.md).

### Tenant-scoped deployments

The host runs in `FORGE_TENANT_MODE=single` (default) or `multi` (ADR-031).
`single` behaves like a normal single-org install and pins the reserved
`default` tenant; the shell hides every tenant control. In `multi`:

- **Login** selects a tenant from your memberships (`forge_user_tenants`), then
  a **product** from the products your roles carry. One membership and one
  product enter directly; several show pickers. Super administrators
  (`is_super_admin`) log in to `Global`, may switch tenants and see the whole
  product catalog.
- **Users** — membership is the authority. New accounts are stamped with the
  selected tenant; a user of another tenant answers `404`, exactly like an
  unknown id (update, delete, password reset), and login refuses accounts with
  no active membership.
- **Departments and roles** — departments belong to the tenant. A tenant's
  administrator is an ordinary member holding the tenant system role of every
  assigned product; no role blueprint exists, so nothing is cloned into a
  tenant. A tenant is
  created with at least one administrator, and a create or edit that names none
  is refused (`tenant_admin_required`). Tenants author their business roles
  inside a product. Shared menus stay read-only for tenant operators.
- **Sample tenant** (`FORGE_SEED_SAMPLES=1`) — `tenant_b_admin` belongs to
  `tenant-b` and holds no wildcard: the `*` is the `is_super_admin` flag only, so
  the sample account gains authority only when a product system role is granted.
- **Data** — tenant-owned tables are filtered in application SQL **and**
  protected by Postgres row-level security; a missing filter cannot leak rows.
  Tenant admins never see the tenant switcher and stay inside their tenant.
- **Settings** — deployment-scoped settings are shared reads owned by platform
  administrators; tenant-scoped settings are per-tenant overrides.
- The `tenant` attribute itself is required only by the **user and department**
  handlers: a session without it is refused there (`403 tenant_required`). Menu
  writes are platform-only; role writes need a concrete domain and stay inside
  the product ceiling.
- **AI routes / budgets / resolve / usage** — tenant operators do not hand-type
  a tenant id; the server stamps the session tenant. Platform administrators
  (`*`) may still set tenant overrides or leave a route global.
- **Members** — Admin list/detail/lifecycle is filtered to your session tenant
  (`403 tenant_required` without it; cross-tenant ids → `404`). C-end login and
  registration default to `FORGE_MEMBER_TENANT` (or optional
  `X-Forge-Tenant` when `FORGE_MEMBER_TENANT_HEADER` is set); sessions carry
  `forge_members.tenant_id` into payment.
- **CRM** — customers / contacts / opportunities / activities / products declare
  `tenant_id` and follow the same stamp + list/get isolation as orders.
- **Commerce / distribution / affiliate** — Admin resources declare `tenant_id`
  the same way. Commerce writes stamp the session/tenant-context tenant;
  storefront orders carry the member tenant and can only buy that tenant's or
  global products. Distribution accruals inherit `ModuleContext.tenant`.

The "last super administrator" protection counts the whole deployment, not one
tenant: on the normal path a tenant may lose its only super administrator while
another tenant still has one, and the deployment keeps at least one (direct
database edits bypass the guard).

Operational details: [`ops/MULTI-TENANCY.md`](ops/MULTI-TENANCY.md).

## Menus

Open **Identity & access → Menus** (requires menu permissions). The dedicated
tree page replaces the old generic CRUD dialog for menus.

Operators can:

1. Create a **directory**, **menu**, **button**, or **link** (external URL;
   optionally iframe). Buttons are grant targets: they need a permission code and
   a `menu`/`directory` parent, and carry no route, icon, or tab fields.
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

### Button permissions

Every published permission code must be carried by a menu or button node; a code
without a node fails CI (`menu_coverage` / `rbac_menu_coverage`). Buttons hang
under a page (`menu`) or a directory, never carry `path`/`component_key`/
`redirect`/`link_url`, and stay hidden from the sider and command palette — they
exist only in the **Roles** grant tree. Changing a node's permission code
re-materializes every role holding that node.

On **Roles**, grant nodes in the shared tree. The tree lists enabled pages plus
every button; buttons are the only way to grant an action code (for example
`orders.create`) without granting the whole resource.

Role and menu edits re-materialize every holder: permission codes, the
`data_scope` / `data_scope_depts` attributes and `perm_version` are rewritten in
one save, then the holder's sessions are revoked. An edit that changes nothing
writes nothing (no spurious logouts). Disabled and deleted accounts are skipped —
re-enabling an account re-resolves its authorization from its current roles.

## Resource management

Data resources are derived from the enabled Admin schema. A resource page generally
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

The file area supports metadata listing, upload, download, and soft delete.
Depending on deployment and storage driver:

- local storage always uploads through the Admin API proxy
- S3/OSS can use browser direct upload when the provider enables
  **direct upload** (progress + cancel in the upload dialog); otherwise the
  same proxy path is used
- every upload still finishes with a server-side **complete** check (size,
  type, hash, quota)
- downloads support resume (Range) and show the original filename
- deleting a file hides it immediately; storage reclaims the object after a
  retention window (about 7 days)
- file size, formats, and image limits come from Admin → File storage → Upload
  policies (global boundary + named purpose policies)

If an upload is rejected, open Upload policies and check the boundary / default
policy size and format catalog. Product surfaces bind purpose on the server;
the Files library uses the effective `default` policy and shows dynamic size /
format hints from `capabilities`. For direct-upload network failures, confirm
bucket CORS and the provider public endpoint before retrying.

## Messaging

The messaging Module can expose:

- an operator inbox
- campaigns and audience targeting
- message templates (email + SMS mapping) with preview / test-send
- delivery jobs and suppressions
- channel configuration and delivery status

Channel pickers reflect live capability: unconfigured SMTP/SMS is disabled with
a reason and cannot be published. Choose a locale for templated email. When SMS
is selected, pick a messaging template that has `sms_mapping` for that intent
and supply params; marketing SMS also requires an opt-out mode (carrier keyword
or per-recipient link).

Campaign delivery is asynchronous. A successful submit means the work was
**Accepted** (已受理), not that every recipient was delivered. Statuses include
`sent`, `failed`, `skipped` (for example suppressed / opted-out marketing), and
`uncertain` (ambiguous provider outcome or crashed lease — use manual retry;
automatic retry does not re-send uncertain rows). Transactional mail still
reaches users who opted out of marketing.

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

Aliyun and Tencent SMS require approved verification templates for codes.
Campaign SMS mappings are configured on messaging templates, not on the
verification template fields in the integrations vault. SMTP requires STARTTLS
or implicit TLS; plaintext SMTP is not offered.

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
- **Budgets** own first-class spend policies: platform / tenant / route scope,
  day or month windows, hard or soft stop, and multiple alert thresholds.
  Every matching policy constrains a call; status and alert events are on the
  same page.
- **Routes** (purposes) bind RouteKeys to ordered Deployments, prompt bindings,
  admission, and an optional `budget_policy_id`. Use the row **resolve preview**
  drawer to validate a RouteKey before production traffic.

Use connection **test** and route **resolve preview** before enabling an
assistant in production. Keep secrets in the vault; never copy them into tickets.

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
