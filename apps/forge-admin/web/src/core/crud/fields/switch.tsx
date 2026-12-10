import { Switch } from "antd";
import type { FieldBinding } from "./types";

export function SwitchField({ checked, onChange }: FieldBinding) {
  return <Switch checked={checked} onChange={onChange} />;
}
