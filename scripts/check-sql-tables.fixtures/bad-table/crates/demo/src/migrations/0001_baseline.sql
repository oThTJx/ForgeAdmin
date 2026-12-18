-- Fixture: one real table. `forge_usage_daily` is referenced from Rust but
-- created by no migration, which is the incident this gate exists for.
CREATE TABLE public.forge_orders (
    id text PRIMARY KEY,
    tenant_id text NOT NULL
);