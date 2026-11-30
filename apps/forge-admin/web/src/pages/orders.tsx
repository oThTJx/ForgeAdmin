import {
  Create,
  Edit,
  List,
  Show,
  useForm,
  useTable,
} from "@refinedev/antd";
import { Form, Input, InputNumber, Table } from "antd";
import { useTranslation } from "react-i18next";

export function OrderList() {
  const { t } = useTranslation();
  const { tableProps } = useTable({ resource: "orders" });
  return (
    <List>
      <Table {...tableProps} rowKey="id">
        <Table.Column dataIndex="id" title="ID" />
        <Table.Column dataIndex="title" title={t("orders.fieldTitle")} />
        <Table.Column dataIndex="qty" title={t("orders.qty")} />
        <Table.Column dataIndex="owner_id" title={t("orders.owner")} />
        <Table.Column dataIndex="site" title={t("orders.site")} />
      </Table>
    </List>
  );
}

function OrderForm() {
  const { t } = useTranslation();
  return (
    <>
      <Form.Item name="title" label={t("orders.fieldTitle")} rules={[{ required: true }]}>
        <Input />
      </Form.Item>
      <Form.Item name="qty" label={t("orders.qty")} rules={[{ required: true }]}>
        <InputNumber style={{ width: "100%" }} />
      </Form.Item>
      <Form.Item name="owner_id" label={t("orders.owner")}>
        <Input />
      </Form.Item>
      <Form.Item name="site" label={t("orders.site")}>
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
