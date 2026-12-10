import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { checkRuntimeSchemaDrift, type SchemaDriftStatus } from "@/core/resources/runtime";
import { shellManifest } from "@/runtime/manifest";
import { client } from "@/runtime/forge-client";
import {
  SchemaDriftContext,
  type SchemaDriftContextValue,
} from "@/core/resources/schema-drift-context";

const GUARD_MESSAGE_KEY = "schema.driftBlocked";

export function SchemaDriftProvider({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<SchemaDriftStatus | null>(null);
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(async () => {
    setLoading(true);
    const next = await checkRuntimeSchemaDrift(
      client,
      shellManifest.schemaChecksum,
    );
    setStatus(next);
    const reason = next.matched
      ? null
      : t(GUARD_MESSAGE_KEY, {
          expected: next.expected,
          actual: next.actual ?? "—",
        });
    client.setMutationGuard(reason);
    setLoading(false);
  }, [t]);

  useEffect(() => {
    void refresh();
    return () => {
      client.setMutationGuard(null);
    };
    // Boot once per authenticated shell mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const value = useMemo<SchemaDriftContextValue>(
    () => ({
      status,
      loading,
      drifted: Boolean(status && !status.matched),
      refresh,
    }),
    [status, loading, refresh],
  );

  return (
    <SchemaDriftContext.Provider value={value}>
      {children}
    </SchemaDriftContext.Provider>
  );
}
