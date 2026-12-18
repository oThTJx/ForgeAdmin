import { adminQueryKeys } from "@/core/query/keys";
import { client } from "@/runtime/forge-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

/** Session scope a settings page reads; the server annotates every entry. */
export type SettingsScope = "deployment" | "tenant" | "tenant_product";

/** `GET /admin/settings` entry. One row is one runtime switch. */
export type SettingsEntry = {
  key: string;
  value_type: "bool" | "int" | "string";
  scope: "deployment" | "tenant" | "tenant_product";
  group: string;
  title_i18n: Record<string, string>;
  description?: string | null;
  default?: unknown;
  value?: unknown;
  source?: string;
  has_tenant_override?: boolean;
};

const SETTINGS_PATH = "/admin/settings";

async function fetchSettings(): Promise<SettingsEntry[]> {
  const body = await client.get<{ data: SettingsEntry[] }>(SETTINGS_PATH);
  return body.data ?? [];
}

/**
 * The server returns the whole list; a page only owns its scope. Deployment
 * keeps the transactional channel keys, tenant scopes never see them.
 */
function entriesForScope(
  entries: SettingsEntry[],
  scope: SettingsScope,
): SettingsEntry[] {
  return entries.filter(
    (entry) =>
      entry.scope === scope &&
      (scope === "deployment" || !entry.key.startsWith("system_channel.")),
  );
}

/** Settings the current session scope may edit. */
export function useSettingsEntries(scope: SettingsScope) {
  return useQuery({
    queryKey: adminQueryKeys.settings.entries(scope),
    queryFn: async () => entriesForScope(await fetchSettings(), scope),
  });
}

/**
 * Write one entry and refresh every settings page: the list is shared, so the
 * deployment and tenant views cannot drift apart after a save.
 */
export function useUpdateSetting() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (input: { key: string; value: unknown }) => {
      await client.put(
        `${SETTINGS_PATH}/${encodeURIComponent(input.key)}`,
        { value: input.value },
      );
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({
        queryKey: adminQueryKeys.settings.all(),
      });
    },
  });
}
