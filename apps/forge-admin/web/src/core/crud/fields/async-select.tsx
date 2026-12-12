import { Select } from "antd";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { FieldEditor, SelectOption } from "@/core/resources/resource-registry";
import { crudHttp } from "@/core/crud/http";
import { queryPolicy } from "@/core/query/policies";
import { relationOptionsKey } from "@/core/query/resource-keys";
import type { FieldBinding } from "./types";

type Row = Record<string, unknown>;

/** Default page size for relation / asyncSelect option fetches. */
export const DEFAULT_RELATION_OPTION_LIMIT = 50;

export function relationOptionLimit(editor: FieldEditor): number {
  if (editor.type !== "asyncSelect") return DEFAULT_RELATION_OPTION_LIMIT;
  return editor.limit ?? DEFAULT_RELATION_OPTION_LIMIT;
}

export async function loadRelationOptions(
  editor: FieldEditor,
): Promise<SelectOption[]> {
  if (editor.type !== "asyncSelect" || !editor.endpoint) return Promise.resolve([]);
  const limit = relationOptionLimit(editor);
  const body = await crudHttp().get<{ data: unknown[] }>(
    `${editor.endpoint}?pagination[page]=1&pagination[pageSize]=${limit}`,
  );
  return (body.data ?? []).map((item) => {
    if (typeof item === "string") return { label: item, value: item };
    const row = item as Row;
    const value = editor.valueField ? row[editor.valueField] : row.id;
    const label = editor.labelField ? row[editor.labelField] : value;
    return {
      value: (value ?? "") as string | number,
      label: label == null ? String(value ?? "") : String(label),
    };
  });
}

/** Relation picker backed by an async endpoint (`asyncSelect` editor). */
export function AsyncSelectField({
  editor,
  value,
  onChange,
}: FieldBinding & { editor: FieldEditor }) {
  const { t } = useTranslation();
  const query = useQuery({
    queryKey: relationOptionsKey(
      editor.type === "asyncSelect" ? editor.endpoint! : "",
      editor.type === "asyncSelect" ? editor.labelField : undefined,
      editor.type === "asyncSelect" ? editor.valueField : undefined,
    ),
    queryFn: () => loadRelationOptions(editor),
    retry: false,
    staleTime: queryPolicy.reference.staleTime,
    gcTime: queryPolicy.reference.gcTime,
    refetchOnMount: queryPolicy.reference.refetchOnMount,
    enabled: editor.type === "asyncSelect" && Boolean(editor.endpoint),
  });

  return (
    <Select
      value={value as string | string[] | undefined}
      onChange={onChange}
      showSearch
      loading={query.isFetching}
      optionFilterProp="label"
      allowClear={editor.type === "asyncSelect" ? (editor.allowClear ?? true) : true}
      mode={editor.type === "asyncSelect" && editor.multiple ? "multiple" : undefined}
      options={query.data ?? []}
      placeholder={t("common.select")}
    />
  );
}

export { AsyncSelectField as RelationField };
