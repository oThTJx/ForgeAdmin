import {
  Create,
  Edit,
  List,
  Show,
  useForm,
  useTable,
} from "@refinedev/antd";
import { Form, Input, InputNumber, Table } from "antd";

export function OrderList() {
  const { tableProps } = useTable({ resource: "orders" });
  return (
    <List>
      <Table {...tableProps} rowKey="id">
        <Table.Column dataIndex="id" title="ID" />
        <Table.Column dataIndex="title" title="标题" />
        <Table.Column dataIndex="qty" title="数量" />
        <Table.Column dataIndex="owner_id" title="所有者" />
        <Table.Column dataIndex="site" title="站点" />
      </Table>
    </List>
  );
}

function OrderForm() {
  return (
    <>
      <Form.Item name="title" label="标题" rules={[{ required: true }]}>
        <Input />
      </Form.Item>
      <Form.Item name="qty" label="数量" rules={[{ required: true }]}>
        <InputNumber style={{ width: "100%" }} />
      </Form.Item>
      <Form.Item name="owner_id" label="所有者">
        <Input />
      </Form.Item>
      <Form.Item name="site" label="站点">
        <Input />
      </Form.Item>
    </>
  );
}

export function OrderCreate() {
  const { formProps, saveButtonProps } = useForm({ resource: "orders" });
  return (
    <Create saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <OrderForm />
      </Form>
    </Create>
  );
}

export function OrderEdit() {
  const { formProps, saveButtonProps } = useForm({ resource: "orders" });
  return (
    <Edit saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <OrderForm />
      </Form>
    </Edit>
  );
}

export function OrderShow() {
  const { formProps } = useForm({ resource: "orders", action: "edit" });
  return (
    <Show>
      <Form {...formProps} layout="vertical">
        <OrderForm />
      </Form>
    </Show>
  );
}
