import { Input } from "antd";
import { useTranslation } from "react-i18next";
import type { FieldEditor } from "@/core/resources/resource-registry";
import type { FieldBinding } from "./types";

export function TextField({
  value,
  onChange,
}: FieldBinding) {
  return (
    <Input
      value={value as string | undefined}
      onChange={(event) => onChange?.(event.target.value)}
      allowClear
    />
  );
}

export function PasswordField({ value, onChange }: FieldBinding) {
  const { t } = useTranslation();
  return (
    <Input.Password
      value={value as string | undefined}
      onChange={(event) => onChange?.(event.target.value)}
      placeholder={t("users.passwordRule")}
      autoComplete="new-password"
    />
  );
}

export function TextAreaField({
  editor,
  value,
  onChange,
}: FieldBinding & { editor: FieldEditor }) {
  const rows = editor.type === "textarea" ? (editor.rows ?? 3) : 3;
  return (
    <Input.TextArea
      value={value as string | undefined}
      onChange={(event) => onChange?.(event.target.value)}
      rows={rows}
    />
  );
}
