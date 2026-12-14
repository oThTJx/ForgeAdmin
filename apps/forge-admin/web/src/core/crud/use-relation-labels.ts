import { useQueries } from "@tanstack/react-query";
import { useMemo } from "react";
import { loadRelationOptions } from "@/core/crud/fields/async-select";
import { queryPolicy } from "@/core/query/policies";
import { relationOptionsKey } from "@/core/query/resource-keys";
import type { CrudResource } from "@/core/resources/resource-registry";

type Row = Record<string, unknown>;

function collectIds(rows: ReadonlyArray<Row>, key: string): string[] {
  const ids = new Set<string>();
  for (const row of rows) {
    const value = row[key];
    const list = Array.isArray(value) ? value : [value];
    for (const item of list) {
      if (item == null || item === "") continue;
      ids.add(String(item));
    }
  }
  return [...ids].sort();
}

/**
 * Labels for asyncSelect columns shown in tables / detail drawers.
 * Resolves only the ids actually present on the current page so labels stay
 * correct beyond the first option page.
 */
export function useRelationLabels(
  resource: CrudResource,
  rows: ReadonlyArray<Row>,
) {
  const entries = useMemo(
    () =>
      resource.columns.filter(
        (column) =>
          column.editor?.type === "asyncSelect" && Boolean(column.editor.endpoint),
      ),
    [resource.columns],
  );
  const valueSets = useMemo(
    () => entries.map((column) => collectIds(rows, column.key)),
    [entries, rows],
  );
  const queries = useQueries({
    queries: entries.map((column, index) => {
      const editor = column.editor!;
      const values = valueSets[index];
      return {
        queryKey: relationOptionsKey(
          editor.endpoint!,
          editor.labelField,
          editor.valueField,
          values.length ? `in:${values.join(",")}` : "",
        ),
        queryFn: () => loadRelationOptions(editor, { values }),
        retry: false,
        staleTime: queryPolicy.reference.staleTime,
        gcTime: queryPolicy.reference.gcTime,
        refetchOnMount: queryPolicy.reference.refetchOnMount,
        enabled: values.length > 0,
      };
    }),
  });

  // useQueries returns a fresh array every render; pin on data identity /
  // updatedAt so the Maps stay referentially stable across parent re-renders.
  const dataFingerprint = queries
    .map((query) => `${query.dataUpdatedAt}:${query.fetchStatus}:${query.data === undefined ? "0" : "1"}`)
    .join("|");
  const dataRows = useMemo(
    () => queries.map((query) => query.data),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- fingerprint tracks data identity
    [dataFingerprint],
  );

  return useMemo(
    () =>
      Object.fromEntries(
        entries.map((column, index) => [
          column.key,
          new Map(
            (dataRows[index] ?? []).map((option) => [
              String(option.value),
              option.label ?? String(option.value),
            ]),
          ),
        ]),
      ),
    [dataRows, entries],
  );
}
