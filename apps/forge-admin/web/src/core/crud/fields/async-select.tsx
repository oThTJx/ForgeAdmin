import { Select } from "antd";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { FieldEditor, SelectOption } from "@/core/resources/resource-registry";
import { crudHttp } from "@/core/crud/http";
import { queryPolicy } from "@/core/query/policies";
import { relationOptionsKey } from "@/core/query/resource-keys";
import type { FieldBinding } from "./types";

type Row = Record<string, unknown>;

/** Default option page size for relation / asyncSelect queries. */
export const DEFAULT_RELATION_OPTION_LIMIT = 50;

const SEARCH_DEBOUNCE_MS = 300;

export type RelationOptionQuery = {
  /** Cross-field keyword search (`q`). */
  keyword?: string;
  /** Resolve specific ids (current selection echo / page rows). */
  values?: string[];
};

export function relationOptionLimit(editor: FieldEditor): number {
  if (editor.type !== "asyncSelect") return DEFAULT_RELATION_OPTION_LIMIT;
  return editor.limit ?? DEFAULT_RELATION_OPTION_LIMIT;
}

function valueFieldOf(editor: FieldEditor): string {
  return editor.valueField ?? "id";
}

export function relationQueryVariant(query: RelationOptionQuery): string {
  const keyword = query.keyword?.trim();
  if (query.values?.length) return `in:${[...query.values].sort().join(",")}`;
  return keyword ? `q:${keyword}` : "";
}

export async function loadRelationOptions(
  editor: FieldEditor,
  query: RelationOptionQuery = {},
): Promise<SelectOption[]> {
  if (editor.type !== "asyncSelect" || !editor.endpoint) return Promise.resolve([]);
  const valueField = valueFieldOf(editor);
  const keyword = query.keyword?.trim();
  const values = query.values?.filter(Boolean) ?? [];
  const pageSize = values.length
    ? Math.max(values.length, 1)
    : relationOptionLimit(editor);
  const params = new URLSearchParams();
  params.set("pagination[page]", "1");
  params.set("pagination[pageSize]", String(pageSize));
  if (keyword) params.set("q", keyword);
  if (values.length) params.set(`filters[${valueField}][in]`, values.join(","));
  const body = await crudHttp().get<{ data: unknown[] }>(
    `${editor.endpoint}?${params.toString()}`,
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

function selectedIds(value: unknown): string[] {
  const list = Array.isArray(value) ? value : value == null ? [] : [value];
  return list
    .map((item) => (item == null ? "" : String(item)))
    .filter((item) => item !== "");
}

/** Relation picker backed by an async endpoint (`asyncSelect` editor). */
export function AsyncSelectField({
  editor,
  value,
  onChange,
}: FieldBinding & { editor: FieldEditor }) {
  const { t } = useTranslation();
  const [keyword, setKeyword] = useState("");
  const [debouncedKeyword, setDebouncedKeyword] = useState("");

  useEffect(() => {
    const timer = window.setTimeout(
      () => setDebouncedKeyword(keyword.trim()),
      SEARCH_DEBOUNCE_MS,
    );
    return () => window.clearTimeout(timer);
  }, [keyword]);

  const enabled = editor.type === "asyncSelect" && Boolean(editor.endpoint);
  const endpoint = editor.type === "asyncSelect" ? editor.endpoint! : "";
  const labelField = editor.type === "asyncSelect" ? editor.labelField : undefined;
  const valueField = valueFieldOf(editor);
  const ids = useMemo(() => selectedIds(value), [value]);

  const optionsQuery = useQuery({
    queryKey: relationOptionsKey(
      endpoint,
      labelField,
      valueField,
      relationQueryVariant({ keyword: debouncedKeyword }),
    ),
    queryFn: () => loadRelationOptions(editor, { keyword: debouncedKeyword }),
    retry: false,
    staleTime: queryPolicy.reference.staleTime,
    gcTime: queryPolicy.reference.gcTime,
    refetchOnMount: queryPolicy.reference.refetchOnMount,
    enabled,
  });

  // Keep the current selection labelled even when it is outside the visible page.
  const selectedQuery = useQuery({
    queryKey: relationOptionsKey(endpoint, labelField, valueField, relationQueryVariant({ values: ids })),
    queryFn: () => loadRelationOptions(editor, { values: ids }),
    retry: false,
    staleTime: queryPolicy.reference.staleTime,
    gcTime: queryPolicy.reference.gcTime,
    refetchOnMount: queryPolicy.reference.refetchOnMount,
    enabled: enabled && ids.length > 0,
  });

  const options = useMemo(() => {
    const merged = new Map<string, SelectOption>();
    for (const option of selectedQuery.data ?? []) {
      merged.set(String(option.value), option);
    }
    for (const option of optionsQuery.data ?? []) {
      merged.set(String(option.value), option);
    }
    return [...merged.values()];
  }, [optionsQuery.data, selectedQuery.data]);

  return (
    <Select
      value={value as string | string[] | undefined}
      onChange={onChange}
      showSearch
      filterOption={false}
      onSearch={setKeyword}
      onOpenChange={(open) => {
        if (!open) setKeyword("");
      }}
      loading={optionsQuery.isFetching}
      allowClear={editor.type === "asyncSelect" ? (editor.allowClear ?? true) : true}
      mode={editor.type === "asyncSelect" && editor.multiple ? "multiple" : undefined}
      options={options}
      placeholder={t("common.select")}
    />
  );
}

export { AsyncSelectField as RelationField };
