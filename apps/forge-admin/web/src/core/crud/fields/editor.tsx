import { Select } from "antd";
import { useTranslation } from "react-i18next";
import type { ColumnDef } from "@/core/resources/resource-registry";
import { crudComponentKeys } from "@/core/crud/http";
import { AsyncSelectField } from "./async-select";
import { DataScopeField } from "./data-scope";
import { DeptTreeField } from "./dept-tree";
import { NumberField } from "./number";
import { PermissionCodeField } from "./permission-code";
import { PermissionCodesField } from "./permission-codes";
import { SelectField, TagsField } from "./select";
import { SwitchField } from "./switch";
import { PasswordField, TextAreaField, TextField } from "./text";
import type { FieldBinding } from "./types";

export function EditorField({
  column,
  value,
  checked,
  onChange,
}: { column: ColumnDef } & FieldBinding) {
  const { t } = useTranslation();
  const editor = column.editor ?? { type: "text" as const };
  switch (editor.type) {
    case "password":
      return <PasswordField value={value} onChange={onChange} />;
    case "textarea":
      return <TextAreaField editor={editor} value={value} onChange={onChange} />;
    case "number":
      return <NumberField editor={editor} value={value} onChange={onChange} />;
    case "switch":
      return <SwitchField checked={checked} onChange={onChange} />;
    case "select":
      return <SelectField editor={editor} value={value} onChange={onChange} />;
    case "asyncSelect":
      return <AsyncSelectField editor={editor} value={value} onChange={onChange} />;
    case "tags":
      return <TagsField editor={editor} value={value} onChange={onChange} />;
    case "permissionCode":
      return (
        <PermissionCodeField
          value={value as string | undefined}
          onChange={(next) => onChange?.(next)}
        />
      );
    case "permissionTree":
      return (
        <PermissionCodesField
          value={value as string[] | undefined}
          onChange={(next) => onChange?.(next)}
        />
      );
    case "dataScope":
      return (
        <DataScopeField
          value={value as string | undefined}
          onChange={(next) => onChange?.(next)}
        />
      );
    case "deptTree":
      return (
        <DeptTreeField
          value={value as string[] | undefined}
          onChange={(next) => onChange?.(next)}
        />
      );
    case "componentKey":
      return (
        <Select
          showSearch
          allowClear
          value={value as string | undefined}
          onChange={onChange}
          optionFilterProp="label"
          placeholder={t("menus.componentKeyHint")}
          options={[...crudComponentKeys()].sort().map((key) => ({
            value: key,
            label: key,
          }))}
        />
      );
    default:
      return <TextField value={value} onChange={onChange} />;
  }
}
