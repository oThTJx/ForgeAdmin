import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function ParamsPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("params.title")}
      listPath="/admin/params"
      writePath="/admin/params"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: t("params.key"), dataIndex: "key", required: true },
        { title: t("params.value"), dataIndex: "value", required: true },
        { title: t("params.remark"), dataIndex: "remark" },
      ]}
      toBody={(row) => ({
        id: row.id,
        key: row.key,
        value: row.value,
        remark: row.remark || null,
      })}
    />
  );
}
