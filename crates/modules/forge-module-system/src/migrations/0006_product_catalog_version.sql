-- Monotonic product catalog version; instances poll it to refresh snapshots.
CREATE TABLE IF NOT EXISTS public.forge_product_catalog_version (
    id integer PRIMARY KEY,
    version bigint NOT NULL DEFAULT 1,
    CONSTRAINT forge_product_catalog_version_singleton CHECK (id = 1)
);
INSERT INTO public.forge_product_catalog_version (id, version)
VALUES (1, 1)
ON CONFLICT (id) DO NOTHING;
