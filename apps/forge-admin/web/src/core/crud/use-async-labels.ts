import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { loadRelationOptions } from "@/core/crud/fields/async-select";
import { queryPolicy } from "@/core/query/policies";
import { relationOptionsKey } from "@/core/query/resource-keys";
import type { FieldEditor } from "@/core/resources/resource-registry";

/**
 * Resolve display labels for ids rendered outside a CrudResource
 * (custom tables). Shares the relation-options query cache.
 */
export function useAsyncLabels(editor: FieldEditor, ids: ReadonlyArray<string>) {
  const values = useMemo(
    () => [...new Set(ids.filter((id) => id !== ""))].sort(),
    [ids],
  );
  const query = useQuery({
    queryKey: relationOptionsKey(
      editor.endpoint ?? "",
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
  });
  return useMemo(
    () =>
      new Map(
        (query.data ?? []).map((option) => [
          String(option.value),
          option.label ?? String(option.value),
        ]),
      ),
    [query.data],
  );
}
