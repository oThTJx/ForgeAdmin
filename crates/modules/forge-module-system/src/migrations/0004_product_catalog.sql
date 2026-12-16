-- contract: product catalog moves from products.toml to runtime DB authority (pre-release)
CREATE TABLE IF NOT EXISTS public.forge_products (
    id text PRIMARY KEY,
    title text NOT NULL,
    title_i18n jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS public.forge_product_apps (
    product_id text NOT NULL,
    app_key text NOT NULL,
    CONSTRAINT forge_product_apps_pkey PRIMARY KEY (product_id, app_key),
    CONSTRAINT forge_product_apps_fk FOREIGN KEY (product_id)
        REFERENCES public.forge_products(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS public.forge_product_includes (
    product_id text NOT NULL,
    app_key text NOT NULL,
    disabled jsonb NOT NULL DEFAULT '[]'::jsonb,
    CONSTRAINT forge_product_includes_pkey PRIMARY KEY (product_id, app_key),
    CONSTRAINT forge_product_includes_fk FOREIGN KEY (product_id)
        REFERENCES public.forge_products(id) ON DELETE CASCADE
);
