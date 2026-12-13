-- Incremental columns for usage ledger + daily rollup (existing v1 databases).
ALTER TABLE public.forge_ai_invocation
    ADD COLUMN IF NOT EXISTS input_tokens bigint DEFAULT 0 NOT NULL;
ALTER TABLE public.forge_ai_invocation
    ADD COLUMN IF NOT EXISTS output_tokens bigint DEFAULT 0 NOT NULL;
ALTER TABLE public.forge_ai_invocation
    ADD COLUMN IF NOT EXISTS media_units bigint DEFAULT 0 NOT NULL;

ALTER TABLE public.forge_ai_usage_daily
    ADD COLUMN IF NOT EXISTS invocations bigint DEFAULT 0 NOT NULL;
ALTER TABLE public.forge_ai_usage_daily
    ADD COLUMN IF NOT EXISTS media_units bigint DEFAULT 0 NOT NULL;
