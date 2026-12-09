import {
  App,
  Button,
  Card,
  Form,
  Input,
  Modal,
  Select,
  Switch,
  Table,
  Tabs,
  Tag,
  Typography,
} from "antd";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";
import { adminApi } from "@/forge-client";
import { adminQueryKeys } from "@/admin/query/keys";
import { useAsyncResource } from "@/shell/use-async-resource";

type Row = Record<string, unknown>;
type ApplyResponse = {
  data: Row;
  apply_status?: { status?: string; message?: string };
};

const providers = [
  { value: "wechat", label: "WeChat Pay" },
  { value: "alipay", label: "Alipay" },
];

const appTypes = [
  { value: "wechat_mnp", label: "WeChat Mini Program" },
  { value: "wechat_oa", label: "WeChat Official Account" },
  { value: "wechat_app", label: "WeChat Mobile App" },
  { value: "alipay_app", label: "Alipay Application" },
];

const scenes = [
  { value: "wechat_native", label: "WeChat Native / PC scan" },
  { value: "wechat_jsapi", label: "WeChat JSAPI / Official Account" },
  { value: "wechat_mini_program", label: "WeChat Mini Program" },
  { value: "wechat_app", label: "WeChat APP" },
  { value: "wechat_h5", label: "WeChat H5" },
  { value: "alipay_page", label: "Alipay Page" },
  { value: "alipay_wap", label: "Alipay WAP" },
  { value: "alipay_app", label: "Alipay APP" },
  { value: "alipay_mini_program", label: "Alipay Mini Program" },
];

const id = (prefix: string) =>
  `${prefix}_${globalThis.crypto?.randomUUID?.().replaceAll("-", "") ?? Date.now()}`;

function applyResult(
  message: { success: (text: string) => void; error: (text: string) => void },
  result: ApplyResponse,
) {
  if (result.apply_status?.status === "apply_error") {
    message.error(result.apply_status.message ?? "Saved, but runtime apply failed");
  } else {
    message.success("Saved and applied");
  }
}

function ApplicationsPanel() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const resource = useAsyncResource(
    adminQueryKeys.payment.applications(),
    useCallback(async () => {
      const result = await adminApi.payment.applications();
      return result.data ?? [];
    }, []),
    [] as Row[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: Row) => {
      const appId = String(values.id ?? id("app"));
      const secrets: Record<string, string> = {};
      if (values.app_secret) secrets.app_secret = String(values.app_secret);
      if (values.private_key) secrets.private_key = String(values.private_key);
      const result = await adminApi.payment.putApplication(appId, {
        provider: values.provider,
        app_type: values.app_type,
        app_id: values.provider_app_id,
        display_name: values.display_name,
        enabled: Boolean(values.enabled),
        secrets,
      });
      return result as ApplyResponse;
    },
    onSuccess: async (result) => {
      applyResult(message, result);
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.applications() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: Row) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            provider: row.provider,
            app_type: row.app_type,
            provider_app_id: row.app_id,
            display_name: row.display_name,
            enabled: row.enabled,
          }
        : { provider: "wechat", app_type: "wechat_mnp", enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card
      title="Provider applications"
      extra={<Button onClick={() => edit()}>New application</Button>}
    >
      <Typography.Paragraph type="secondary">
        The AppID is entered once here. Login and every enabled payment method reference this
        application; it is never duplicated in payment method configuration.
      </Typography.Paragraph>
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Application", dataIndex: "display_name" },
          { title: "Provider", dataIndex: "provider", render: (v) => <Tag>{String(v)}</Tag> },
          { title: "Type", dataIndex: "app_type" },
          { title: "AppID", dataIndex: "app_id" },
          { title: "Enabled", dataIndex: "enabled", render: (v) => (v ? "Yes" : "No") },
          {
            title: "",
            width: 90,
            render: (_, row) => <Button type="link" onClick={() => edit(row)}>Edit</Button>,
          },
        ]}
      />
      <Modal
        title="Application"
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        destroyOnHidden
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)}>
          <Form.Item name="provider" label="Provider" rules={[{ required: true }]}>
            <Select options={providers} disabled={editing} />
          </Form.Item>
          <Form.Item name="app_type" label="Application type" rules={[{ required: true }]}>
            <Select options={appTypes} disabled={editing} />
          </Form.Item>
          <Form.Item name="provider_app_id" label="AppID" rules={[{ required: true }]}>
            <Input autoComplete="off" disabled={editing} />
          </Form.Item>
          <Form.Item name="display_name" label="Display name" rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="app_secret" label="Application secret (write-only)">
            <Input.Password placeholder="Leave blank to keep existing value" />
          </Form.Item>
          <Form.Item name="private_key" label="Application private key (write-only)">
            <Input.Password placeholder="Only when this provider requires an application key" />
          </Form.Item>
          <Form.Item name="enabled" label="Enabled" valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function MerchantsPanel() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const resource = useAsyncResource(
    adminQueryKeys.payment.merchants(),
    useCallback(async () => {
      const result = await adminApi.payment.merchants();
      return result.data ?? [];
    }, []),
    [] as Row[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: Row) => {
      const merchantId = String(values.id ?? id("merchant"));
      const secrets: Record<string, string> = {};
      for (const field of [
        "private_key",
        "cert_serial",
        "api_v3_key",
        "app_cert_sn",
        "root_cert_sn",
        "platform_public_key",
        "alipay_public_key",
        "alipay_sandbox",
        "alipay_gateway_url",
      ]) {
        if (values[field]) secrets[field] = String(values[field]);
      }
      const result = await adminApi.payment.putMerchant(merchantId, {
        provider: values.provider,
        merchant_id: values.provider_merchant_id,
        display_name: values.display_name,
        enabled: Boolean(values.enabled),
        secrets,
      });
      return result as ApplyResponse;
    },
    onSuccess: async (result) => {
      applyResult(message, result);
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.merchants() });
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.trustKeys() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: Row) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            provider: row.provider,
            provider_merchant_id: row.merchant_id,
            display_name: row.display_name,
            enabled: row.enabled,
          }
        : { provider: "wechat", enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card
      title="Merchant credentials"
      extra={<Button onClick={() => edit()}>New merchant</Button>}
    >
      <Typography.Paragraph type="secondary">
        Signing secrets are write-only and encrypted in the integrations vault. Trusted platform
        verification keys stay separate from merchant signing keys.
      </Typography.Paragraph>
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Merchant", dataIndex: "display_name" },
          { title: "Provider", dataIndex: "provider", render: (v) => <Tag>{String(v)}</Tag> },
          { title: "Merchant ID", dataIndex: "merchant_id" },
          { title: "Connection", dataIndex: "connection_id", ellipsis: true },
          { title: "Enabled", dataIndex: "enabled", render: (v) => (v ? "Yes" : "No") },
          {
            title: "",
            width: 90,
            render: (_, row) => <Button type="link" onClick={() => edit(row)}>Edit</Button>,
          },
        ]}
      />
      <Modal
        title="Merchant credentials"
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        destroyOnHidden
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)}>
          <Form.Item name="provider" label="Provider" rules={[{ required: true }]}>
            <Select options={providers} disabled={editing} />
          </Form.Item>
          <Form.Item name="provider_merchant_id" label="Merchant ID" rules={[{ required: true }]}>
            <Input autoComplete="off" disabled={editing} />
          </Form.Item>
          <Form.Item name="display_name" label="Display name" rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          {[
            ["private_key", "Merchant private key"],
            ["cert_serial", "Merchant certificate serial"],
            ["api_v3_key", "WeChat API v3 key"],
            ["app_cert_sn", "Alipay application certificate SN"],
            ["root_cert_sn", "Alipay root certificate SN"],
            ["platform_public_key", "Provider public key material"],
            ["alipay_public_key", "Alipay public key material"],
            ["alipay_sandbox", "Alipay sandbox (1/true or 0/false)"],
            ["alipay_gateway_url", "Alipay gateway override (optional)"],
          ].map(([field, label]) => (
            <Form.Item key={field} name={field} label={`${label} (write-only)`}>
              <Input.Password placeholder="Leave blank to keep existing value" />
            </Form.Item>
          ))}
          <Form.Item name="enabled" label="Enabled" valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function TrustKeysPanel() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm();
  const [open, setOpen] = useState(false);
  const merchants = useAsyncResource(
    adminQueryKeys.payment.merchants(),
    useCallback(async () => (await adminApi.payment.merchants()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.trustKeys(),
    useCallback(async () => (await adminApi.payment.trustKeys()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: Row) => {
      const result = await adminApi.payment.putTrustKey(String(values.id ?? id("trust")), {
        provider: values.provider,
        scope: values.scope,
        scope_id: values.scope_id || null,
        key_id: values.key_id,
        secret_ref: values.secret_ref,
        valid_from_unix: Math.floor(Date.now() / 1000),
        valid_until_unix: null,
        enabled: Boolean(values.enabled),
      });
      return result as ApplyResponse;
    },
    onSuccess: async (result) => {
      applyResult(message, result);
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.trustKeys() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  return (
    <Card
      title="Provider trust keys"
      extra={<Button onClick={() => { form.resetFields(); form.setFieldsValue({ provider: "wechat", scope: "merchant", enabled: true }); setOpen(true); }}>New trust key</Button>}
    >
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Provider", dataIndex: "provider" },
          { title: "Scope", dataIndex: "scope" },
          { title: "Scope ID", dataIndex: "scope_id" },
          { title: "Key ID / serial", dataIndex: "key_id" },
          { title: "Secret reference", dataIndex: "secret_ref", ellipsis: true },
          { title: "Enabled", dataIndex: "enabled", render: (v) => (v ? "Yes" : "No") },
        ]}
      />
      <Modal
        title="Provider trust key"
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        destroyOnHidden
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)}>
          <Form.Item name="provider" label="Provider" rules={[{ required: true }]}>
            <Select options={providers} />
          </Form.Item>
          <Form.Item name="scope" label="Scope" rules={[{ required: true }]}>
            <Select
              options={[
                { value: "provider", label: "Provider" },
                { value: "application", label: "Application" },
                { value: "merchant", label: "Merchant" },
              ]}
            />
          </Form.Item>
          <Form.Item name="scope_id" label="Scope ID">
            <Input placeholder="Application ID or merchant credential ID" />
          </Form.Item>
          <Form.Item
            name="merchant_connection"
            label="Merchant connection"
            tooltip="Selecting a merchant fills the vault reference automatically."
          >
            <Select
              allowClear
              options={merchants.data
                .filter((row) => row.connection_id)
                .map((row) => ({
                  value: String(row.connection_id),
                  label: `${row.display_name} (${row.merchant_id})`,
                }))}
              onChange={(value) => {
                const merchant = merchants.data.find((row) => row.connection_id === value);
                if (!merchant) return;
                form.setFieldsValue({
                  provider: merchant.provider,
                  scope: "merchant",
                  scope_id: merchant.id,
                  secret_ref: `${merchant.connection_id}:platform_public_key`,
                });
              }}
            />
          </Form.Item>
          <Form.Item name="key_id" label="Key ID or certificate serial" rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="secret_ref" label="Vault reference" rules={[{ required: true }]}>
            <Input placeholder="connection_id:field" />
          </Form.Item>
          <Form.Item name="enabled" label="Enabled" valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function BindingsPanel() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const apps = useAsyncResource(
    adminQueryKeys.payment.applications(),
    useCallback(async () => (await adminApi.payment.applications()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const merchants = useAsyncResource(
    adminQueryKeys.payment.merchants(),
    useCallback(async () => (await adminApi.payment.merchants()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.bindings(),
    useCallback(async () => (await adminApi.payment.bindings()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: Row) => {
      const result = await adminApi.payment.putBinding(String(values.id ?? id("binding")), {
        public_id: values.public_id,
        application_id: values.application_id,
        merchant_credential_id: values.merchant_credential_id,
        enabled: Boolean(values.enabled),
      });
      return result as ApplyResponse;
    },
    onSuccess: async (result) => {
      applyResult(message, result);
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.bindings() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: Row) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            public_id: row.public_id,
            application_id: row.application_id,
            merchant_credential_id: row.merchant_credential_id,
            enabled: row.enabled,
          }
        : { enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card
      title="Application / merchant bindings"
      extra={<Button onClick={() => edit()}>New binding</Button>}
    >
      <Typography.Paragraph type="secondary">
        A binding authorizes one existing application to use one existing merchant. Its opaque
        public ID is the callback routing key.
      </Typography.Paragraph>
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Application", dataIndex: "application_id" },
          { title: "Merchant credential", dataIndex: "merchant_credential_id" },
          { title: "Callback public ID", dataIndex: "public_id" },
          { title: "Enabled", dataIndex: "enabled", render: (v) => (v ? "Yes" : "No") },
          {
            title: "",
            width: 90,
            render: (_, row) => <Button type="link" onClick={() => edit(row)}>Edit</Button>,
          },
        ]}
      />
      <Modal
        title="Payment binding"
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        destroyOnHidden
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)}>
          <Form.Item name="public_id" label="Opaque callback public ID" rules={[{ required: true }]}>
            <Input disabled={editing} />
          </Form.Item>
          <Form.Item name="application_id" label="Application" rules={[{ required: true }]}>
            <Select
              disabled={editing}
              options={apps.data.map((row) => ({
                value: row.id,
                label: `${row.display_name} (${row.app_id})`,
              }))}
            />
          </Form.Item>
          <Form.Item name="merchant_credential_id" label="Merchant credential" rules={[{ required: true }]}>
            <Select
              disabled={editing}
              options={merchants.data.map((row) => ({
                value: row.id,
                label: `${row.display_name} (${row.merchant_id})`,
              }))}
            />
          </Form.Item>
          <Form.Item name="enabled" label="Enabled" valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function MethodsPanel() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const bindings = useAsyncResource(
    adminQueryKeys.payment.bindings(),
    useCallback(async () => (await adminApi.payment.bindings()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.methods(),
    useCallback(async () => (await adminApi.payment.methods()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: Row) => {
      const result = await adminApi.payment.putMethod(String(values.id ?? id("method")), {
        binding_id: values.binding_id,
        provider: String(values.scene).startsWith("alipay") ? "alipay" : "wechat",
        scene: values.scene,
        display_name: values.display_name,
        allowed_return_urls: String(values.return_urls ?? "")
          .split(/\r?\n/)
          .map((value) => value.trim())
          .filter(Boolean),
        enabled: Boolean(values.enabled),
      });
      return result as ApplyResponse;
    },
    onSuccess: async (result) => {
      applyResult(message, result);
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.methods() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: Row) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            binding_id: row.binding_id,
            scene: row.scene,
            display_name: row.display_name,
            return_urls: (row.allowed_return_urls as string[] | undefined)?.join("\n"),
            enabled: row.enabled,
          }
        : { enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card title="Payment methods" extra={<Button onClick={() => edit()}>New method</Button>}>
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Method", dataIndex: "display_name" },
          { title: "Provider", dataIndex: "provider" },
          { title: "Scene", dataIndex: "scene" },
          { title: "Binding", dataIndex: "binding_id" },
          { title: "Enabled", dataIndex: "enabled", render: (v) => (v ? "Yes" : "No") },
          { title: "", width: 90, render: (_, row) => <Button type="link" onClick={() => edit(row)}>Edit</Button> },
        ]}
      />
      <Modal
        title="Payment method"
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        destroyOnHidden
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)}>
          <Form.Item name="binding_id" label="Binding" rules={[{ required: true }]}>
            <Select
              disabled={editing}
              options={bindings.data.map((row) => ({
                value: row.id,
                label: `${row.public_id} (${row.application_id})`,
              }))}
            />
          </Form.Item>
          <Form.Item name="scene" label="Scene" rules={[{ required: true }]}>
            <Select options={scenes} disabled={editing} />
          </Form.Item>
          <Form.Item name="display_name" label="Display name" rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="return_urls" label="Allowed return URLs (one exact HTTPS URL per line)">
            <Input.TextArea rows={4} />
          </Form.Item>
          <Form.Item name="enabled" label="Enabled" valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

export function PaymentConfigPage() {
  const { t } = useTranslation();
  return (
    <AdminPage title={t("integrations.title")}>
      <Tabs
        items={[
          { key: "applications", label: "Applications", children: <ApplicationsPanel /> },
          { key: "merchants", label: "Merchants", children: <MerchantsPanel /> },
          { key: "trust", label: "Trust keys", children: <TrustKeysPanel /> },
          { key: "bindings", label: "Bindings", children: <BindingsPanel /> },
          { key: "methods", label: "Methods", children: <MethodsPanel /> },
        ]}
      />
    </AdminPage>
  );
}
