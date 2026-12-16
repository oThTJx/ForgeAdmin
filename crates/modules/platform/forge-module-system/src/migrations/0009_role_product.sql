-- contract: additive role product ownership + system flag (no data rewrite)
-- `product_id` is the product a role belongs to (NULL = not product-scoped);
-- `system` marks platform-seeded rows, distinct from the tenant `builtin`
-- wildcard. Development branch only: folded into `0001_baseline.sql` by the
-- baseline reset, no upgrade path is kept.
ALTER TABLE public.forge_roles
  ADD COLUMN product_id text,
  ADD COLUMN system boolean NOT NULL DEFAULT false;
CREATE INDEX IF NOT EXISTS forge_roles_product_idx
  ON public.forge_roles (tenant_id, product_id);
