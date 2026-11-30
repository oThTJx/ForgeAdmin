import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function OrderList() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("orders.title")}
      listPath="/admin/orders"
      writePath="/admin/orders"
      versionField="version"
      softDelete
      excel
      batchDelete
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: t("orders.fieldTitle"), dataIndex: "title", required: true },
        { title: t("orders.qty"), dataIndex: "qty", required: true, editor: { type: "number" } },
        { title: t("orders.owner"), dataIndex: "owner_id" },
        { title: t("orders.site"), dataIndex: "site" },
        { title: t("orders.dept"), dataIndex: "dept_id" },
      ]}
      toBody={(row) => ({
        id: row.id,
        title: row.title,
        qty: row.qty,
        owner_id: row.owner_id || null,
        site: row.site || null,
        dept_id: row.dept_id || null,
        version: row.version,
      })}
    />
  );
}
