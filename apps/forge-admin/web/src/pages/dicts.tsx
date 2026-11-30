import { Tabs } from "antd";
import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function DictsPage() {
  const { t } = useTranslation();
  const tabItems = [
    {
      key: "types",
      label: t("dicts.types"),
      children: (
        <CrudTable
          title={t("dicts.types")}
          listPath="/admin/dict-types"
          writePath="/admin/dict-types"
          columns={[
            { title: "ID", dataIndex: "id", editable: false },
            { title: t("dicts.code"), dataIndex: "code", required: true },
            { title: t("dicts.name"), dataIndex: "name", required: true },
          ]}
        />
      ),
    },
    {
      key: "items",
      label: t("dicts.items"),
      children: (
        <CrudTable
          title={t("dicts.items")}
          listPath="/admin/dict-items"
          writePath="/admin/dict-items"
          columns={[
            { title: "ID", dataIndex: "id", editable: false },
            {
              title: t("dicts.typeCode"),
              dataIndex: "type_code",
              required: true,
              editor: {
                type: "asyncSelect",
                endpoint: "/admin/dict-types",
                labelField: "code",
                valueField: "code",
              },
            },
            { title: t("dicts.label"), dataIndex: "label", required: true },
            { title: t("dicts.labelEn"), dataIndex: "label_i18n_en" },
            { title: t("dicts.value"), dataIndex: "value", required: true },
            {
              title: t("dicts.sort"),
              dataIndex: "sort",
              editor: { type: "number" },
            },
          ]}
          prepareInitial={(row) => ({
            ...row,
            label_i18n_en:
              (row.label_i18n as Record<string, string> | undefined)?.[
                "en-US"
              ] ?? "",
          })}
          toBody={(row) => ({
            id: row.id || "",
            type_code: row.type_code,
            label: row.label,
            label_i18n: {
              "zh-CN": String(row.label ?? ""),
              "en-US": String(row.label_i18n_en || row.label || ""),
            },
            value: row.value,
            sort: Number(row.sort ?? 0),
          })}
        />
      ),
    },
  ];

  return <Tabs items={tabItems} />;
}
