import { Select } from "antd";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { permissionParts } from "@/core/platform/permissions";
import { useTranslator } from "@/core/platform/i18n/use-translator";
import { usePermissionCodes } from "@/core/crud/use-permission-codes";

export function PermissionCodeField(props: {
  value?: string;
  onChange?: (value?: string) => void;
}) {
  const { t } = useTranslation();
  const tr = useTranslator();
  const { codes } = usePermissionCodes();

  const options = useMemo(
    () =>
      codes.map((code) => {
        const parts = permissionParts(code, tr);
        return {
          value: code,
          label: `${parts.group} · ${parts.label}`,
        };
      }),
    [codes, tr],
  );

  return (
    <Select
      allowClear
      showSearch
      optionFilterProp="label"
      value={props.value}
      onChange={(next) => props.onChange?.(next)}
      options={options}
      placeholder={t("common.select")}
    />
  );
}
