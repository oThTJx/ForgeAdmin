import { useQueries } from "@tanstack/react-query";
import { useMemo } from "react";
import { loadRelationOptions } from "@/core/crud/fields/async-select";
import { queryPolicy } from "@/core/query/policies";
import { relationOptionsKey } from "@/core/query/resource-keys";
import type { CrudResource } from "@/core/resources/resource-registry";

/** Labels for asyncSelect columns shown in the table / detail drawers. */
export function useRelationLabels(resource: CrudResource) {
  const entries = useMemo(
    () =>
      resource.columns.filter(
        (column) =>
          column.editor?.type === "asyncSelect" &&
          Boolean(column.editor.endpoint) &&
          !column.hideInTable,
      ),
    [resource.columns],
  );
  const queries = useQueries({
    queries: entries.map((column) => {
      const editor = column.editor!;
      return {
        queryKey: relationOptionsKey(
          editor.endpoint!,
          editor.labelField,
          editor.valueField,
        ),
        queryFn: () => loadRelationOptions(editor),
        retry: false,
        staleTime: queryPolicy.reference.staleTime,
        gcTime: queryPolicy.reference.gcTime,
        refetchOnMount: queryPolicy.reference.refetchOnMount,
      };
    }),
  });
  return useMemo(
    () =>
      Object.fromEntries(
        entries.map((column, index) => [
          column.key,
          new Map(
            (queries[index]?.data ?? []).map((option) => [
              String(option.value),
              option.label ?? String(option.value),
            ]),
          ),
        ]),
      ),
    [entries, queries],
  );
}
