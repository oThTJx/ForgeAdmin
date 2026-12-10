import { InputNumber } from "antd";
import type { FieldEditor } from "@/core/resources/resource-registry";
import type { FieldBinding } from "./types";

export function NumberField({
  editor,
  value,
  onChange,
}: FieldBinding & { editor: FieldEditor }) {
  const min = editor.type === "number" ? editor.min : undefined;
  const precision = editor.type === "number" ? editor.precision : undefined;
  return (
    <InputNumber
      value={value as number | undefined}
      onChange={onChange}
      min={min}
      precision={precision}
      style={{ width: "100%" }}
    />
  );
}
