import { useCallback, useMemo } from "react";
import { adminQueryKeys } from "@/core/query/keys";
import { adminApi } from "@/runtime/forge-client";
import { useAsyncResource } from "@/runtime/use-async-resource";
import { orderProviders, providerState, type ProviderCard } from "./model";

export type ProviderCatalogSummary = {
  configured: number;
  active: number;
  needsAttention: number;
};

export function useProviderCatalog(kind: string) {
  const resource = useAsyncResource(
    adminQueryKeys.integrations.providers(kind),
    useCallback(async () => {
      const response = await adminApi.integrations.list<ProviderCard>(
        kind === "*" ? undefined : kind,
      );
      return response.providers;
    }, [kind]),
    [] as ProviderCard[],
  );
  const providers = useMemo(
    () => orderProviders(kind, resource.data),
    [kind, resource.data],
  );
  const summary = useMemo(() => {
    let configured = 0;
    let active = 0;
    let needsAttention = 0;
    for (const provider of providers) {
      if (provider.connection) configured += 1;
      if (provider.connection?.enabled) active += 1;
      if (["attention", "error", "pending"].includes(providerState(provider).key)) {
        needsAttention += 1;
      }
    }
    return { configured, active, needsAttention } satisfies ProviderCatalogSummary;
  }, [providers]);

  return { providers, resource, summary };
}
