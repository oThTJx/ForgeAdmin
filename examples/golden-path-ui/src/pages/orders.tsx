import {
  Create,
  DeleteButton,
  Edit,
  EditButton,
  List,
  Show,
  ShowButton,
  useForm,
  useTable,
} from "@refinedev/antd";
import { useShow } from "@refinedev/core";
import { Form, Input, InputNumber, Space, Table, Tag } from "antd";

type Order = {
  id: string;
  title: string;
  qty: number;
  owner_id: string;
  site?: string;
};

export function OrderList() {
  const { tableProps } = useTable<Order>({
    syncWithLocation: true,
  });

  return (
    <List>
      <Table {...tableProps} rowKey="id">
        <Table.Column dataIndex="id" title="ID" width={100} />
        <Table.Column dataIndex="title" title="标题" />
        <Table.Column dataIndex="qty" title="数量" width={90} />
        <Table.Column dataIndex="owner_id" title="Owner" width={120} />
        <Table.Column
          dataIndex="site"
          title="Site"
          width={100}
          render={(v?: string) => (v ? <Tag>{v}</Tag> : "—")}
        />
        <Table.Column
          title=""
          dataIndex="actions"
          width={140}
          render={(_, record: Order) => (
            <Space>
              <ShowButton hideText size="small" recordItemId={record.id} />
              <EditButton hideText size="small" recordItemId={record.id} />
              <DeleteButton hideText size="small" recordItemId={record.id} />
            </Space>
          )}
        />
      </Table>
    </List>
  );
}

function OrderFields({ withId }: { withId?: boolean }) {
  return (
    <>
      {withId ? (
        <Form.Item
          label="ID"
          name="id"
          rules={[{ required: true, message: "必填" }]}
          initialValue={`o-${Date.now()}`}
        >
          <Input />
        </Form.Item>
      ) : null}
      <Form.Item
        label="标题"
        name="title"
        rules={[{ required: true, message: "必填" }]}
      >
        <Input />
      </Form.Item>
      <Form.Item
        label="数量"
        name="qty"
        rules={[{ required: true, message: "必填" }]}
      >
        <InputNumber style={{ width: "100%" }} min={0} />
      </Form.Item>
      <Form.Item
        label="Owner"
        name="owner_id"
        rules={[{ required: true, message: "必填" }]}
      >
        <Input />
      </Form.Item>
      <Form.Item label="Site" name="site">
        <Input placeholder="east / west / …" />
      </Form.Item>
    </>
  );
}

export function OrderCreate() {
  const { formProps, saveButtonProps } = useForm<Order>();
  return (
    <Create saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <OrderFields withId />
      </Form>
    </Create>
  );
}

export function OrderEdit() {
  const { formProps, saveButtonProps } = useForm<Order>();
  return (
    <Edit saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <OrderFields />
      </Form>
    </Edit>
  );
}

export function OrderShow() {
  const { query } = useShow<Order>();
  const record = query?.data?.data;
  return (
    <Show isLoading={query?.isLoading}>
      <p>
        <strong>ID：</strong>
        {record?.id}
      </p>
      <p>
        <strong>标题：</strong>
        {record?.title}
      </p>
      <p>
        <strong>数量：</strong>
        {record?.qty}
      </p>
      <p>
        <strong>Owner：</strong>
        {record?.owner_id}
      </p>
      <p>
        <strong>Site：</strong>
        {record?.site ?? "—"}
      </p>
    </Show>
  );
}
