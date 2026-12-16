-- Identity domains (design 2026-12-16 §6 / §9): RBAC is one implementation with
-- the domain as a parameter, mirroring `forge_user_apps`.
-- contract: drop forge_roles_tenant_nonempty / forge_roles_tenant_name_key and
-- forge_user_tenants_tenant_nonempty / forge_user_tenants_pkey, tenant_id
-- becomes NULLable, replaced by domain checks + (scope, tenant_id) unique keys.
-- Existing rows keep `scope = 'tenant'` via the column default, so legacy
-- tenant role/membership reads/writes are unchanged.
--
-- - `scope = 'tenant'`     → `tenant_id` is a real tenant id (legacy default);
-- - `scope = 'deployment'` → `tenant_id` is NULL (platform domain).
--
-- `forge_roles` / `forge_user_tenants` stay RLS-exempt (`rls/0001_policies.sql`
-- exempt list, `relrowsecurity = false`): isolation comes from domain-filtered
-- queries plus handler checks, never from row-level policies.

-- Roles ------------------------------------------------------------------
ALTER TABLE public.forge_roles ADD COLUMN scope text NOT NULL DEFAULT 'tenant';
ALTER TABLE public.forge_roles ALTER COLUMN tenant_id DROP NOT NULL;
ALTER TABLE public.forge_roles DROP CONSTRAINT forge_roles_tenant_nonempty;
ALTER TABLE public.forge_roles
  ADD CONSTRAINT forge_roles_scope_check CHECK (scope IN ('deployment','tenant'));
ALTER TABLE public.forge_roles
  ADD CONSTRAINT forge_roles_scope_tenant_check
  CHECK ((scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
      OR (scope = 'deployment' AND tenant_id IS NULL));
-- The existing uniqueness is a CONSTRAINT (not a bare index): a deployment role
-- still has a name, so the domain key must span scope + nullable tenant.
ALTER TABLE public.forge_roles DROP CONSTRAINT IF EXISTS forge_roles_tenant_name_key;
CREATE UNIQUE INDEX forge_roles_domain_name_key
  ON public.forge_roles (scope, tenant_id, name) NULLS NOT DISTINCT;

-- Memberships ------------------------------------------------------------
ALTER TABLE public.forge_user_tenants ADD COLUMN scope text NOT NULL DEFAULT 'tenant';
-- The primary key spans tenant_id, and PostgreSQL refuses `DROP NOT NULL` on a
-- key column ("column is a primary key"), so the key goes first: it is replaced
-- by the domain unique key below once a deployment row (tenant_id NULL) exists.
ALTER TABLE public.forge_user_tenants DROP CONSTRAINT forge_user_tenants_pkey;
ALTER TABLE public.forge_user_tenants ALTER COLUMN tenant_id DROP NOT NULL;
ALTER TABLE public.forge_user_tenants DROP CONSTRAINT forge_user_tenants_tenant_nonempty;
ALTER TABLE public.forge_user_tenants
  ADD CONSTRAINT forge_user_tenants_scope_check CHECK (scope IN ('deployment','tenant'));
ALTER TABLE public.forge_user_tenants
  ADD CONSTRAINT forge_user_tenants_scope_tenant_check
  CHECK ((scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
      OR (scope = 'deployment' AND tenant_id IS NULL));
-- The primary key spanned tenant_id, so a deployment row (tenant_id NULL) could
-- not exist under it: it was dropped above and is replaced by the domain unique
-- key here.
CREATE UNIQUE INDEX forge_user_tenants_domain_key
  ON public.forge_user_tenants (user_id, scope, tenant_id) NULLS NOT DISTINCT;
