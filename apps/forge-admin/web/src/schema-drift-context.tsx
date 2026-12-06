import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import {
  checkRuntimeSchemaDrift,
  type SchemaDriftStatus,
} from "@/admin";
import { shellManifest } from "./shell/manifest";
import { client } from "./forge-client";

type SchemaDriftContextValue = {
  status: SchemaDriftStatus | null;
  loading: boolean;
  /** True when boot check finished and checksums disagree (or meta failed). */
  drifted: boolean;
  refresh: () => Promise<void>;
};

const SchemaDriftContext = createContext<SchemaDriftContextValue | null>(null);

const GUARD_MESSAGE_KEY = "schema.driftBlocked";

export function SchemaDriftProvider({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<SchemaDriftStatus | null>(null);
  const [loading, setLoading] = useState(true);

  const refresh = async () => {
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
  };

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
    [status, loading],
  );

  return (
    <SchemaDriftContext.Provider value={value}>
      {children}
    </SchemaDriftContext.Provider>
  );
}

export function useSchemaDrift(): SchemaDriftContextValue {
  const ctx = useContext(SchemaDriftContext);
  if (!ctx) {
    return {
      status: null,
      loading: false,
      drifted: false,
      refresh: async () => undefined,
    };
  }
  return ctx;
}
