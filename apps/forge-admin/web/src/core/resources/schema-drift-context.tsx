import { createContext, useContext } from "react";
import type { SchemaDriftStatus } from "@/core/resources/runtime";

export type SchemaDriftContextValue = {
  status: SchemaDriftStatus | null;
  loading: boolean;
  /** True when boot check finished and checksums disagree (or meta failed). */
  drifted: boolean;
  refresh: () => Promise<void>;
};

export const SchemaDriftContext = createContext<SchemaDriftContextValue | null>(null);

export function useSchemaDrift(): SchemaDriftContextValue {
  return (
    useContext(SchemaDriftContext) ?? {
      status: null,
      loading: false,
      drifted: false,
      refresh: async () => undefined,
    }
  );
}
