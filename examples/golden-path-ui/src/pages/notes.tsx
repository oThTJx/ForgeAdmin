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
import { Form, Input, InputNumber, Space, Switch, Table, Tag } from "antd";

type Note = {
  id: string;
  owner_id: string;
  title: string;
  published: boolean;
  site?: string;
  internal_score?: number;
};

export function NoteList() {
  const { tableProps } = useTable<Note>({
    syncWithLocation: true,
  });

  return (
    <List>
      <Table {...tableProps} rowKey="id">
        <Table.Column dataIndex="id" title="ID" width={100} />
        <Table.Column dataIndex="title" title="标题" />
        <Table.Column dataIndex="owner_id" title="Owner" width={120} />
        <Table.Column
          dataIndex="site"
          title="Site"
          width={100}
          render={(v?: string) => (v ? <Tag>{v}</Tag> : "—")}
        />
        <Table.Column
          dataIndex="published"
          title="发布"
          width={90}
          render={(v: boolean) => (v ? "是" : "否")}
        />
        <Table.Column
          dataIndex="internal_score"
          title="Score"
          width={90}
          render={(v?: number) => (v === undefined ? "—" : v)}
        />
        <Table.Column
          title=""
          dataIndex="actions"
          width={140}
          render={(_, record: Note) => (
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

function NoteFields({ withId }: { withId?: boolean }) {
  return (
    <>
      {withId ? (
        <Form.Item
          label="ID"
          name="id"
          rules={[{ required: true, message: "必填" }]}
          initialValue={`n-${Date.now()}`}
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
        label="Owner"
        name="owner_id"
        rules={[{ required: true, message: "必填" }]}
      >
        <Input />
      </Form.Item>
      <Form.Item label="Site" name="site">
        <Input placeholder="east / west / …" />
      </Form.Item>
      <Form.Item
        label="发布"
        name="published"
        valuePropName="checked"
        initialValue={false}
      >
        <Switch />
      </Form.Item>
      <Form.Item label="Internal score" name="internal_score">
        <InputNumber style={{ width: "100%" }} />
      </Form.Item>
    </>
  );
}

export function NoteCreate() {
  const { formProps, saveButtonProps } = useForm<Note>();
  return (
    <Create saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <NoteFields withId />
      </Form>
    </Create>
  );
}

export function NoteEdit() {
  const { formProps, saveButtonProps } = useForm<Note>();
  return (
    <Edit saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <NoteFields />
      </Form>
    </Edit>
  );
}

export function NoteShow() {
  const { query } = useShow<Note>();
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
        <strong>Owner：</strong>
        {record?.owner_id}
      </p>
      <p>
        <strong>Site：</strong>
        {record?.site ?? "—"}
      </p>
      <p>
        <strong>发布：</strong>
        {record?.published ? "是" : "否"}
      </p>
      <p>
        <strong>Score：</strong>
        {record?.internal_score ?? "—"}
      </p>
    </Show>
  );
}
