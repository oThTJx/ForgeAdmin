-- contract: additive product surface + product-level menu ceiling (no data rewrite)
ALTER TABLE public.forge_products
  ADD COLUMN icon text,
  ADD COLUMN sort integer NOT NULL DEFAULT 0,
  ADD COLUMN home_path text NOT NULL DEFAULT '',
  ADD COLUMN menu_mode text NOT NULL DEFAULT 'all'
    CHECK (menu_mode IN ('all','explicit'));

CREATE TABLE IF NOT EXISTS public.forge_product_menu_scope (
    product_id text NOT NULL REFERENCES public.forge_products(id) ON DELETE CASCADE,
    app_key    text NOT NULL,
    menu_id    text NOT NULL,
    PRIMARY KEY (product_id, app_key, menu_id)
);
