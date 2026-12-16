-- contract: Hosted modules become product-installable features (pre-release)
CREATE TABLE IF NOT EXISTS public.forge_product_features (
    product_id text NOT NULL,
    feature_id text NOT NULL,
    CONSTRAINT forge_product_features_pkey PRIMARY KEY (product_id, feature_id),
    CONSTRAINT forge_product_features_fk FOREIGN KEY (product_id)
        REFERENCES public.forge_products(id) ON DELETE CASCADE
);

-- Preserve existing distribution behaviour for the default commerce product.
INSERT INTO public.forge_product_features (product_id, feature_id)
SELECT id, 'forge.module.distribution'
FROM public.forge_products
WHERE id = 'commerce.suite'
ON CONFLICT DO NOTHING;
