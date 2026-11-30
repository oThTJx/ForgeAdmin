import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function UsersPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("users.title")}
      listPath="/admin/users"
      writePath="/admin/users"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: t("users.username"), dataIndex: "username", required: true },
        {
          title: t("users.status"),
          dataIndex: "status",
          editor: {
            type: "select",
            options: [
              { label: t("users.active"), value: "active" },
              { label: t("users.disabled"), value: "disabled" },
            ],
          },
        },
        {
          title: t("users.dept"),
          dataIndex: "dept_id",
          editor: {
            type: "asyncSelect",
            endpoint: "/admin/depts",
            labelField: "name",
            valueField: "id",
          },
        },
        {
          title: t("users.roles"),
          dataIndex: "role_ids",
          editor: {
            type: "asyncSelect",
            endpoint: "/admin/roles",
            labelField: "name",
            valueField: "id",
            multiple: true,
          },
        },
        { title: t("users.password"), dataIndex: "password" },
      ]}
      toBody={(row) => ({
        username: row.username,
        password: row.password || undefined,
        status: row.status || "active",
        dept_id: row.dept_id || undefined,
        role_ids: Array.isArray(row.role_ids) ? row.role_ids : [],
        allowed_entries: Array.isArray(row.allowed_entries)
          ? row.allowed_entries
          : ["admin"],
      })}
    />
  );
}
