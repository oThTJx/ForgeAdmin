-- Fixture: the same shipped table as `bad-table`, plus the incident shape
-- without the dangling reference.
CREATE TABLE public.forge_orders (
    id text PRIMARY KEY,
    tenant_id text NOT NULL
);