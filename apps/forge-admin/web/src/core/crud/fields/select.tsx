import { Select } from "antd";
import { useTranslation } from "react-i18next";
import { editorLabel, type FieldEditor, type SelectOption } from "@/core/resources/resource-registry";
import type { FieldBinding } from "./types";

export function editorOptions(editor: FieldEditor | undefined): SelectOption[] {
  return editor?.type === "select" || editor?.type === "tags" ? (editor.options ?? []) : [];
}

const EMPTY_OPTION_INDEX = new Map<string, SelectOption>();
const optionIndexCache = new WeakMap<object, Map<string, SelectOption>>();

/** Value → option index for O(1) status/select label lookups in cell renders. */
export function editorOptionIndex(
  editor: FieldEditor | undefined,
): Map<string, SelectOption> {
  if (!editor || (editor.type !== "select" && editor.type !== "tags")) {
    return EMPTY_OPTION_INDEX;
  }
  const cached = optionIndexCache.get(editor);
  if (cached) return cached;
  const map = new Map(
    editorOptions(editor).map((option) => [String(option.value), option]),
  );
  optionIndexCache.set(editor, map);
  return map;
}

export function SelectField({
  editor,
  value,
  onChange,
}: FieldBinding & { editor: FieldEditor }) {
  const { t } = useTranslation();
  const tr = t as unknown as (key: string, vars?: Record<string, string | number>) => string;
  const allowClear = editor.type === "select" ? (editor.allowClear ?? true) : true;
  const multiple = editor.type === "select" ? editor.multiple : undefined;
  return (
    <Select
      value={value as string | string[] | undefined}
      onChange={onChange}
      allowClear={allowClear}
      mode={multiple ? "multiple" : undefined}
      options={editorOptions(editor).map((option) => ({
        value: option.value,
        label: editorLabel(option, tr),
      }))}
    />
  );
}

export function TagsField({
  editor,
  value,
  onChange,
}: FieldBinding & { editor: FieldEditor }) {
  return (
    <Select
      value={value as string[] | undefined}
      onChange={onChange}
      mode="tags"
      allowClear
      options={editorOptions(editor).map((option) => ({
        value: option.value,
        label: option.label ?? String(option.value),
      }))}
    />
  );
}
