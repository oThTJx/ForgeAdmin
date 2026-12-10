import { Select } from "antd";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { FieldEditor, SelectOption } from "@/core";
import { crudHttp } from "@/core/crud/http";
import { relationOptionsKey } from "@/core/query/resource-keys";
import type { FieldBinding } from "./types";

type Row = Record<string, unknown>;

export async function loadRelationOptions(editor: FieldEditor): Promise<SelectOption[]> {
  if (editor.type !== "asyncSelect" || !editor.endpoint) return Promise.resolve([]);
  const body = await crudHttp().get<{ data: unknown[] }>(`${editor.endpoint}?_limit=200`);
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
