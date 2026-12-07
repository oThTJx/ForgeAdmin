import { useCallback, useEffect, useState } from "react";
import { App } from "antd";
import { useTranslation } from "react-i18next";
import { adminApi } from "@/forge-client";
import {
  invalidateResourceCache,
  readResourceCache,
  writeResourceCache,
} from "@/shell/resource-cache";
import type { AiModelRow, AiPolicy, AiProviderRow } from "./types";

const POLICY_KEY = "ai:policy";

function providersToMap(providers: AiProviderRow[]) {
  const map: Record<
    string,
    { base_url: string; api_key_env: string; gateway_url?: string | null }
  > = {};
  for (const p of providers) {
    map[p.name] = {
      base_url: p.base_url,
      api_key_env: p.api_key_env,
      gateway_url: p.gateway_url ?? null,
    };
  }
  return map;
}

export function useAiPolicy() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [policy, setPolicy] = useState<AiPolicy | null>(
    () => readResourceCache<AiPolicy>(POLICY_KEY)?.data ?? null,
  );
  const [loading, setLoading] = useState(
    () => readResourceCache<AiPolicy>(POLICY_KEY) == null,
  );
  const [saving, setSaving] = useState(false);

  const reload = useCallback(async () => {
    setLoading(true);
    try {
      const data = await adminApi.ai.policy();
      const next = data as AiPolicy;
      setPolicy(next);
      writeResourceCache(POLICY_KEY, next);
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [message]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const saveProviders = useCallback(
    async (
      providers: AiProviderRow[],
      secrets?: Record<string, string | null>,
    ) => {
      setSaving(true);
      try {
        await adminApi.ai.putProviders({
          providers: providersToMap(providers),
          secrets,
        });
        message.success(t("ai.saved"));
        await reload();
      } catch (e) {
        message.error(e instanceof Error ? e.message : String(e));
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [message, reload, t],
  );

  const saveModels = useCallback(
    async (models: AiModelRow[]) => {
      setSaving(true);
      try {
        await adminApi.ai.putModels({ models });
        message.success(t("ai.saved"));
        await reload();
      } catch (e) {
        message.error(e instanceof Error ? e.message : String(e));
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [message, reload, t],
  );

  const saveRouting = useCallback(
    async (body: {
      default: string;
      gateway_url?: string | null;
      purposes: Record<string, string>;
      fallback: Record<string, string[]>;
      limits?: { max_cost_per_run_micros: number; max_tokens_per_call: number } | null;
    }) => {
      setSaving(true);
      try {
        await adminApi.ai.putRouting(body);
        message.success(t("ai.saved"));
        await reload();
      } catch (e) {
        message.error(e instanceof Error ? e.message : String(e));
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [message, reload, t],
  );

  const reset = useCallback(async () => {
    setSaving(true);
    try {
      await adminApi.ai.reset();
      invalidateResourceCache(POLICY_KEY);
      message.success(t("ai.resetOk"));
      await reload();
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
      throw e;
    } finally {
      setSaving(false);
    }
  }, [message, reload, t]);

  return {
    policy,
    setPolicy,
    loading,
    initialLoading: policy === null && loading,
    saving,
    reload,
    saveProviders,
    saveModels,
    saveRouting,
    reset,
  };
}
