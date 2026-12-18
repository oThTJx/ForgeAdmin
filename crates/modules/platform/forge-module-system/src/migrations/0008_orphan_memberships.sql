-- contract: backfills tenant memberships for accounts that only carry the legacy
-- attrs.tenant marker, so the compatibility branch in the users route can be
-- removed. Idempotent: existing rows are never touched.
INSERT INTO forge_user_tenants
    (user_id, scope, tenant_id, role_ids, dept_id, permissions, status, created_at_unix_ms)
SELECT u.id,
       'tenant',
       t.id,
       '[]'::jsonb,
       NULL,
       '[]'::jsonb,
       'active',
       (EXTRACT(EPOCH FROM NOW()) * 1000)::bigint
FROM forge_users u
JOIN forge_tenants t ON t.id = u.attrs ->> 'tenant'
WHERE NOT EXISTS (
    SELECT 1
    FROM forge_user_tenants m
    WHERE m.user_id = u.id
      AND m.scope = 'tenant'
      AND m.tenant_id = t.id
);
