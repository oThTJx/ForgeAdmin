import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function DeptsPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("depts.title")}
      listPath="/admin/depts"
      writePath="/admin/depts"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        {
          title: t("depts.parent"),
          dataIndex: "parent_id",
          editor: {
            type: "asyncSelect",
            endpoint: "/admin/depts",
            labelField: "name",
            valueField: "id",
          },
        },
        { title: t("depts.name"), dataIndex: "name", required: true },
        {
          title: t("depts.sort"),
          dataIndex: "sort",
          editor: { type: "number" },
        },
        {
          title: t("depts.status"),
          dataIndex: "status",
          editor: {
            type: "select",
            options: [
              { label: t("depts.active"), value: "active" },
              { label: t("depts.disabled"), value: "disabled" },
            ],
          },
        },
      ]}
      toBody={(row) => ({
        id: row.id,
        parent_id: row.parent_id || null,
        name: row.name,
        sort: Number(row.sort ?? 0),
        status: row.status || "active",
      })}
    />
  );
}
