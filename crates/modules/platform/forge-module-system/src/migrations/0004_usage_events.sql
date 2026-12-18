-- W7-3: idempotent usage events plus their daily aggregate.
CREATE TABLE public.forge_usage_events (
    tenant_product_id text NOT NULL,
    event_id text NOT NULL,
    metric text NOT NULL,
    amount bigint NOT NULL,
    occurred_at_unix bigint NOT NULL,
    CONSTRAINT forge_usage_events_pkey PRIMARY KEY (tenant_product_id, event_id)
);

CREATE INDEX forge_usage_events_metric_idx
    ON public.forge_usage_events USING btree (tenant_product_id, metric, occurred_at_unix);

CREATE TABLE public.forge_usage_daily (
    tenant_product_id text NOT NULL,
    metric text NOT NULL,
    day date NOT NULL,
    total bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_usage_daily_pkey PRIMARY KEY (tenant_product_id, metric, day)
);
