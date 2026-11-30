import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function RolesPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("roles.title")}
      listPath="/admin/roles"
      writePath="/admin/roles"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: t("roles.name"), dataIndex: "name", required: true },
        {
          title: t("roles.permissions"),
          dataIndex: "permissions",
          required: true,
          editor: {
            type: "asyncSelect",
            endpoint: "/admin/permission-codes",
            multiple: true,
          },
        },
        { title: t("roles.remark"), dataIndex: "remark" },
      ]}
      toBody={(row) => ({
        id: row.id,
        name: row.name,
        permissions: Array.isArray(row.permissions) ? row.permissions : [],
        menu_ids: Array.isArray(row.menu_ids) ? row.menu_ids : [],
        remark: row.remark || null,
      })}
    />
  );
}
