-- contract: policies are dropped/recreated idempotently; no table data changes
-- forge_tenant_products is created by forge.module.system 0003_tenant_products on
-- databases where forge.host.rls v1 already ran; append policies to cover that
-- upgrade path (fresh installs get these from 0001 after all module tables exist).
ALTER TABLE public.forge_tenant_products ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.forge_tenant_products FORCE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS forge_tenant_select ON public.forge_tenant_products;
DROP POLICY IF EXISTS forge_tenant_insert ON public.forge_tenant_products;
DROP POLICY IF EXISTS forge_tenant_update ON public.forge_tenant_products;
DROP POLICY IF EXISTS forge_tenant_delete ON public.forge_tenant_products;

CREATE POLICY forge_tenant_select ON public.forge_tenant_products FOR SELECT USING (
    current_setting('app.platform', true) = 'on'
    OR tenant_id = current_setting('app.tenant_id', true)
);

CREATE POLICY forge_tenant_insert ON public.forge_tenant_products FOR INSERT WITH CHECK (
    current_setting('app.platform', true) = 'on'
    OR tenant_id = current_setting('app.tenant_id', true)
);

CREATE POLICY forge_tenant_update ON public.forge_tenant_products FOR UPDATE USING (
    current_setting('app.platform', true) = 'on'
    OR tenant_id = current_setting('app.tenant_id', true)
) WITH CHECK (
    current_setting('app.platform', true) = 'on'
    OR tenant_id = current_setting('app.tenant_id', true)
);

CREATE POLICY forge_tenant_delete ON public.forge_tenant_products FOR DELETE USING (
    current_setting('app.platform', true) = 'on'
    OR tenant_id = current_setting('app.tenant_id', true)
);
