-- Invocation time indexes for usage rollup / live aggregates.
CREATE INDEX IF NOT EXISTS forge_ai_invocation_finished_created_idx
    ON public.forge_ai_invocation (finished_at_unix_ms, created_at_unix_ms)
    WHERE finished_at_unix_ms IS NOT NULL;
