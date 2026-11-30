import { CrudTable } from "./crud-table";

export function RolesPage() {
  return (
    <CrudTable
      title="角色"
      listPath="/admin/roles"
      writePath="/admin/roles"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: "名称", dataIndex: "name", required: true },
        { title: "权限码(逗号分隔)", dataIndex: "permissions", required: true },
        { title: "备注", dataIndex: "remark" },
      ]}
      toBody={(row) => ({
        id: row.id,
        name: row.name,
        permissions:
          typeof row.permissions === "string"
            ? String(row.permissions)
                .split(",")
                .map((s) => s.trim())
                .filter(Boolean)
            : row.permissions ?? [],
        menu_ids: [],
        remark: row.remark || null,
      })}
    />
  );
}
