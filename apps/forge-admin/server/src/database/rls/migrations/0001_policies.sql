-- contract: policies are dropped/recreated idempotently; no table data changes
-- 2026-12-18 three-scope model:
--   - tenant_product_id tables: tenant + product context must both match; failed closed.
--   - data_scope tables: deployment (platform pool) | tenant | tenant_product exact match.
--   - legacy tenant_id tables: platform (read) or matching tenant; no product dimension.
DO $forge_rls$
DECLARE
    tbl record;
    exempt text[] := ARRAY[
        'forge_sessions','forge_login_logs','forge_user_tenants','forge_roles',
        'forge_api_keys','forge_members','forge_member_sessions','forge_member_social_binds',
        'forge_outbox','forge_jobs','forge_jobs_dead','forge_file_upload_intents','forge_verification_challenges','forge_verification_policies',
        'forge_verification_rate_limits','forge_verification_test_messages',
        'forge_integration_secrets',
        'integration_provider_trust_keys'
    ]::text[];
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('forge_tenant_rls_install'));
    FOR tbl IN
        SELECT c.table_name,
               EXISTS (
                   SELECT 1 FROM information_schema.columns d
                   WHERE d.table_schema = 'public' AND d.table_name = c.table_name
                     AND d.column_name = 'data_scope'
               ) AS has_data_scope,
               EXISTS (
                   SELECT 1 FROM information_schema.columns d
                   WHERE d.table_schema = 'public' AND d.table_name = c.table_name
                     AND d.column_name = 'tenant_product_id'
               ) AS has_tenant_product,
               EXISTS (
                   SELECT 1 FROM information_schema.columns d
                   WHERE d.table_schema = 'public' AND d.table_name = c.table_name
                     AND d.column_name = 'tenant_id'
               ) AS has_tenant
        FROM information_schema.columns c
        WHERE c.table_schema = 'public' AND c.column_name IN ('tenant_id', 'tenant_product_id')
        GROUP BY c.table_name
        ORDER BY c.table_name
    LOOP
        IF tbl.table_name = ANY(exempt) THEN
            CONTINUE;
        END IF;

        -- forge_settings names its scope column `scope` (not `data_scope`),
        -- but obeys the same three explicit scopes with no cross-scope fallback.
        IF tbl.table_name = 'forge_settings' THEN
            EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl.table_name);
            EXECUTE format('ALTER TABLE public.%I FORCE ROW LEVEL SECURITY', tbl.table_name);
            EXECUTE format('DROP POLICY IF EXISTS forge_tenant_select ON public.%I', tbl.table_name);
            EXECUTE format('DROP POLICY IF EXISTS forge_tenant_insert ON public.%I', tbl.table_name);
            EXECUTE format('DROP POLICY IF EXISTS forge_tenant_update ON public.%I', tbl.table_name);
            EXECUTE format('DROP POLICY IF EXISTS forge_tenant_delete ON public.%I', tbl.table_name);
            EXECUTE format(
                'CREATE POLICY forge_tenant_select ON public.%I FOR SELECT USING (
                    (current_setting(''app.platform'', true) = ''on'' AND scope = ''deployment'')
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NULL)
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant_product''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                        AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), ''''))
                )', tbl.table_name);
            EXECUTE format(
                'CREATE POLICY forge_tenant_insert ON public.%I FOR INSERT WITH CHECK (
                    (current_setting(''app.platform'', true) = ''on'' AND scope = ''deployment'')
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NULL)
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant_product''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                        AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), ''''))
                )', tbl.table_name);
            EXECUTE format(
                'CREATE POLICY forge_tenant_update ON public.%I FOR UPDATE USING (
                    (current_setting(''app.platform'', true) = ''on'' AND scope = ''deployment'')
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NULL)
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant_product''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                        AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), ''''))
                ) WITH CHECK (
                    (current_setting(''app.platform'', true) = ''on'' AND scope = ''deployment'')
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NULL)
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant_product''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                        AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), ''''))
                )', tbl.table_name);
            EXECUTE format(
                'CREATE POLICY forge_tenant_delete ON public.%I FOR DELETE USING (
                    (current_setting(''app.platform'', true) = ''on'' AND scope = ''deployment'')
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NULL)
                    OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                        AND scope = ''tenant_product''
                        AND tenant_id = current_setting(''app.tenant_id'', true)
                        AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                        AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), ''''))
                )', tbl.table_name);
            CONTINUE;
        END IF;

        DECLARE
            shared boolean := tbl.table_name = ANY(ARRAY[
                'forge_settings', 'cms_content',
                'forge_ai_route', 'forge_ai_route_target', 'forge_kb_docs'
            ]::text[]);
            boundary_write boolean := tbl.table_name = 'forge_audit';
            dual_scope boolean := tbl.has_data_scope;
            product_scope boolean := tbl.has_tenant_product;
            tenant_using text;
            tenant_check text;
            product_using text;
        BEGIN
        EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl.table_name);
        EXECUTE format('ALTER TABLE public.%I FORCE ROW LEVEL SECURITY', tbl.table_name);

        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_select ON public.%I', tbl.table_name);
        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_insert ON public.%I', tbl.table_name);
        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_update ON public.%I', tbl.table_name);
        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_delete ON public.%I', tbl.table_name);

        IF dual_scope THEN
            IF product_scope THEN
                tenant_using := '((current_setting(''app.platform'', true) = ''on'' AND data_scope = ''deployment'')
                     OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on'' AND data_scope = ''tenant''
                         AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NULL
                         AND tenant_id = current_setting(''app.tenant_id'', true))
                     OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on'' AND data_scope = ''tenant_product''
                         AND tenant_id = current_setting(''app.tenant_id'', true)
                         AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                         AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), '''')))';
            ELSE
                tenant_using := format(
                    '((current_setting(''app.platform'', true) = ''on'' AND data_scope = ''deployment'')
                     OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                         AND data_scope = ''tenant''
                         AND tenant_id = current_setting(''app.tenant_id'', true)))'
                );
            END IF;

            EXECUTE format(
                'CREATE POLICY forge_tenant_select ON public.%I FOR SELECT USING (%s)',
                tbl.table_name, tenant_using
            );

            IF product_scope THEN
                EXECUTE format(
                    'CREATE POLICY forge_tenant_insert ON public.%I FOR INSERT WITH CHECK (
                        (current_setting(''app.platform'', true) = ''on'' AND data_scope = ''deployment'')
                        OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                            AND data_scope = ''tenant''
                            AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NULL
                            AND tenant_id = current_setting(''app.tenant_id'', true))
                        OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                            AND data_scope = ''tenant_product''
                            AND tenant_id = current_setting(''app.tenant_id'', true)
                            AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                            AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), ''''))
                        OR (%s AND data_scope = ''deployment''
                            AND current_setting(''app.tenant_id'', true) = ''__no_tenant__'')
                    )', tbl.table_name, CASE WHEN boundary_write THEN 'TRUE' ELSE 'FALSE' END
                );
            ELSE
                EXECUTE format(
                    'CREATE POLICY forge_tenant_insert ON public.%I FOR INSERT WITH CHECK (
                        (current_setting(''app.platform'', true) = ''on'' AND data_scope = ''deployment'')
                        OR (coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                            AND current_setting(''app.tenant_id'', true) <> ''__no_tenant__''
                            AND data_scope = ''tenant''
                            AND tenant_id = current_setting(''app.tenant_id'', true))
                        OR (%s AND data_scope = ''deployment''
                            AND current_setting(''app.tenant_id'', true) = ''__no_tenant__'')
                    )', tbl.table_name, CASE WHEN boundary_write THEN 'TRUE' ELSE 'FALSE' END
                );
            END IF;

            EXECUTE format(
                'CREATE POLICY forge_tenant_update ON public.%I FOR UPDATE USING (%s) WITH CHECK (%s)',
                tbl.table_name, tenant_using, tenant_using
            );
            EXECUTE format(
                'CREATE POLICY forge_tenant_delete ON public.%I FOR DELETE USING (%s)',
                tbl.table_name, tenant_using
            );
        ELSIF product_scope THEN
            -- Product business data: tenant + tenant_product context required;
            -- the platform pool cannot read/write tenant-product rows.
            product_using := format(
                '(coalesce(current_setting(''app.platform'', true), ''off'') <> ''on''
                  AND tenant_id = current_setting(''app.tenant_id'', true)
                  AND NULLIF(current_setting(''app.tenant_product_id'', true), '''') IS NOT NULL
                  AND tenant_product_id = NULLIF(current_setting(''app.tenant_product_id'', true), ''''))'
            );
            EXECUTE format(
                'CREATE POLICY forge_tenant_select ON public.%I FOR SELECT USING (%s)',
                tbl.table_name, product_using
            );
            EXECUTE format(
                'CREATE POLICY forge_tenant_insert ON public.%I FOR INSERT WITH CHECK (%s)',
                tbl.table_name, product_using
            );
            EXECUTE format(
                'CREATE POLICY forge_tenant_update ON public.%I FOR UPDATE USING (%s) WITH CHECK (%s)',
                tbl.table_name, product_using, product_using
            );
            EXECUTE format(
                'CREATE POLICY forge_tenant_delete ON public.%I FOR DELETE USING (%s)',
                tbl.table_name, product_using
            );
        ELSE
            -- Legacy tenant_id policies (no data_scope / no product column).
            EXECUTE format(
                'CREATE POLICY forge_tenant_select ON public.%I FOR SELECT USING (
                    current_setting(''app.platform'', true) = ''on''
                    OR tenant_id = current_setting(''app.tenant_id'', true)
                    OR (%s AND tenant_id IS NULL)
                )', tbl.table_name, CASE WHEN shared THEN 'TRUE' ELSE 'FALSE' END);

            EXECUTE format(
                'CREATE POLICY forge_tenant_insert ON public.%I FOR INSERT WITH CHECK (
                    current_setting(''app.platform'', true) = ''on''
                    OR tenant_id = current_setting(''app.tenant_id'', true)
                    OR (%s AND tenant_id IS NULL
                        AND current_setting(''app.tenant_id'', true) = ''__no_tenant__'')
                )', tbl.table_name, CASE WHEN boundary_write THEN 'TRUE' ELSE 'FALSE' END);

            EXECUTE format(
                'CREATE POLICY forge_tenant_update ON public.%I FOR UPDATE USING (
                    current_setting(''app.platform'', true) = ''on''
                    OR tenant_id = current_setting(''app.tenant_id'', true)
                    OR (%s AND tenant_id IS NULL)
                ) WITH CHECK (
                    current_setting(''app.platform'', true) = ''on''
                    OR tenant_id = current_setting(''app.tenant_id'', true)
                )', tbl.table_name, CASE WHEN shared THEN 'TRUE' ELSE 'FALSE' END);

            EXECUTE format(
                'CREATE POLICY forge_tenant_delete ON public.%I FOR DELETE USING (
                    current_setting(''app.platform'', true) = ''on''
                    OR tenant_id = current_setting(''app.tenant_id'', true)
                )', tbl.table_name);
        END IF;
        END;
    END LOOP;
END
$forge_rls$;
