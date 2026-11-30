import { CrudTable } from "./crud-table";

export function ParamsPage() {
  return (
    <CrudTable
      title="系统参数"
      listPath="/admin/params"
      writePath="/admin/params"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: "键", dataIndex: "key", required: true },
        { title: "值", dataIndex: "value", required: true },
        { title: "备注", dataIndex: "remark" },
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
