import { CrudTable } from "./crud-table";

export function DeptsPage() {
  return (
    <CrudTable
      title="部门"
      listPath="/admin/depts"
      writePath="/admin/depts"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: "父级", dataIndex: "parent_id" },
        { title: "名称", dataIndex: "name", required: true },
        { title: "排序", dataIndex: "sort" },
        { title: "状态", dataIndex: "status" },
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
