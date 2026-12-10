import { Select } from "antd";
import { useTranslation } from "react-i18next";

export function DataScopeField(props: {
  value?: string;
  onChange?: (value: string) => void;
}) {
  const { t } = useTranslation();
  const options = (["all", "dept_and_sub", "dept", "custom", "self"] as const).map((value) => ({
    value,
    label: t(`roles.dataScope.${value}`),
  }));
  return (
    <Select
      value={props.value ?? "self"}
      options={options}
      onChange={(next) => props.onChange?.(next)}
      style={{ width: "100%" }}
    />
  );
}
